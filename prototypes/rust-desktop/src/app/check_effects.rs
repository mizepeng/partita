//! 在隔离桌面和替身桌面上检查玻璃的动效、画质限制、停止取景和五线谱装饰。只动自己生成的测试文件夹。

use super::check::*;
use super::check_commands::{choose, count, empty, number, yes};
use super::check_fences::*;
use super::fences::Fresh;
use super::*;
use crate::motion::{Detail, Look};
use crate::settings::glass::{GlassQuality, GlassStyle};
use crate::settings::{AppSettings, BackgroundEffect, RollEdge, TabAlignment};

/// 冰晶材质，只给「后一个」标签用，换标签时看得出过渡。
fn ice() -> GlassStyle {
	GlassStyle { ice: 68, ice_scale: 30, softness: 9, hover_sweep: 60, ..GlassStyle::STANDARD }
}

pub fn prepare_effects(root: &Path) -> Result<Takeover> {
	prepare_with(root, false, |settings| {
		settings.set_effect(BackgroundEffect::LiquidGlass);
		settings.default_opacity = 0.2;
		settings.fences[3].members.clear();
		let ice = Some(ice());
		settings.fences.iter_mut().find(|f| f.title == "后一个").expect("有这个标签").glass_material = ice;
	})
}

fn change(app: &mut App, edit: impl FnOnce(&mut AppSettings)) -> Result<()> {
	edit(&mut app.desk.as_mut().expect("检查接管时一定有").settings);
	app.restyle();
	Ok(())
}

fn look(app: &App, title: &str) -> Look {
	fence(app, title).look
}

/// 玻璃都静止了，没有还在消失的。
fn calm(app: &App) -> bool {
	!app.animating() && !app.dirty && app.screens.iter().all(|s| !s.wisping())
}

/// 按住「工作」的标题，拖到让它的左上角落在 `to`。
fn haul(app: &App, name: &str, to: Point) -> Result<()> {
	let (from, bounds) = (title(app, name), fence(app, name).bounds);
	pull(app, from, shift(from, to.x - bounds.left, to.y - bounds.top))
}

/// 「映射」标题栏正中。
fn onto(app: &App) -> Point {
	middle(app.screens[0].frame(index(app, "映射")).bar().offset(fence(app, "映射").bounds.left, fence(app, "映射").bounds.top))
}

fn linked(app: &App) -> bool {
	app.screens[0].linked().is_some_and(|(area, joined)| joined && area.width() > 20)
}

pub fn effects() -> VecDeque<Step> {
	let check = Step::Check;
	let act = Step::Do;
	let mut steps = VecDeque::new();
	steps.extend(settled());
	steps.extend([
		// 图标飞行的光。
		check("图标飞来，光照在玻璃上", |a| a.flying() && look(a, "工作").lamp_count > 0 && look(a, "工作").lamps[0][3] > 0.05, 2.0),
		act("存一张飞来时的", |a| portrait(a, "工作", "动效-飞来")),
		check("落地荡开水波", |a| look(a, "工作").wave_count > 0 && look(a, "工作").waves[0][3] > 0.0, 2.0),
		act("存一张落地的", |a| portrait(a, "工作", "动效-落地")),
		check("落完就静止", |a| calm(a) && look(a, "工作").lamp_count == 0 && look(a, "工作").wave_count == 0, 4.0),
		// 新建和删除。
		act("新建一个分区", |a| {
			NOTED.set(count(a) as u64);
			a.run(Command::New(Fresh::Empty, 0, None))
		}),
		check("从小一圈长出来", |a| count(a) as u64 == NOTED.get() + 1 && a.screens[0].fences.last().is_some_and(|f| f.look.travel[3] > 0.0), 1.0),
		check("长到原来的大小", |a| calm(a) && a.screens[0].fences.last().is_some_and(|f| f.look.travel[3] == 0.0), 2.0),
		act("删掉它", |a| {
			yes(a);
			a.key(crate::keys::Key::Escape, Mods::default())?;
			let number = a.screens[0].fences.last().expect("刚建的").tab().number;
			a.run(Command::Delete(number))
		}),
		check("留下空壳，正在消失", |a| count(a) as u64 == NOTED.get() && a.screens[0].wisping(), 0.0),
		check("空壳没了", calm, 1.0),
		// 液桥。
		act("把一个分区拖到另一个的标题栏上", |a| {
			let to = onto(a);
			haul(a, "工作", Point { x: to.x - 200, y: to.y - 10 })
		}),
		check("松手会合并，两个之间拉着液桥", |a| a.drag.as_ref().is_some_and(|d| d.merge.is_some()) && linked(a), 1.0),
		act("拖开", |a| {
			let from = pointer::HELD.get().expect("正拖着");
			send(a, WM_MOUSEMOVE, shift(from, 0, 900))
		}),
		check("液桥断开", |a| a.screens[0].linked().is_some_and(|l| !l.1), 0.3),
		check("断开以后没了", |a| a.screens[0].linked().is_none() && a.drag.is_some(), 1.0),
		act("拖回标题栏上再放弃", |a| {
			let to = onto(a);
			let bounds = fence(a, "工作").bounds;
			let from = pointer::HELD.get().expect("正拖着");
			send(a, WM_MOUSEMOVE, shift(from, to.x - 200 - bounds.left, to.y - 10 - bounds.top))
		}),
		check("又连上了", linked, 1.0),
		act("按 Esc", |a| {
			a.key(crate::keys::Key::Escape, Mods::default())?;
			let_go(a)
		}),
		check("回到原处，液桥也没了", |a| calm(a) && fence(a, "工作").bounds.left < 700, 2.0),
		// 标签。
		act("换到材质不同的标签", |a| {
			let (s, group) = (&a.screens[0], index(a, "后一个"));
			let (f, other) = (&s.fences[group], 1 - s.fences[group].active);
			let point = f.strips[other].offset(f.whole().left, f.whole().top).middle();
			press(a, point)
		}),
		check("胶囊滑过去，材质跟着变", |a| {
			let look = look(a, "后一个");
			look.mix.is_some_and(|(from, t)| from == GlassStyle::STANDARD && t > 0.0) && look.capsule[2] > look.capsule[0]
		}, 1.0),
		check("变完就是新的材质", |a| look(a, "后一个").mix.is_none() && fence(a, "后一个").skin().material == ice(), 1.0),
		act("鼠标移开", |a| leave(a)),
		check("静止", calm, 3.0),
		act("再移进来", |a| {
			let point = empty(a, "后一个");
			send(a, WM_MOUSEMOVE, point)
		}),
		check("这种材质有扫光", |a| look(a, "后一个").travel[2] > 0.0, 1.0),
		act("鼠标移开", |a| leave(a)),
		check("静止", calm, 3.0),
		act("从标签组里拆出来", |a| {
			let number = number(a, "后一个");
			a.run(Command::Detach(number))
		}),
		check("拉出液桥，马上断开，新的长出来", |a| a.screens[0].linked().is_some_and(|l| !l.1) && look(a, "后一个").travel[3] > 0.0, 0.25),
		check("静止", calm, 2.0),
		// 选中的光晕。
		act("选中两个图标，存一张", |a| {
			let all = names(a, "工作");
			for name in &all[1..3] {
				let at = inside(a, "工作", name);
				a.set_selected(at, true);
			}
			portrait(a, "工作", "动效-选中")
		}),
		act("冰晶材质的也存一张", |a| {
			let number = number(a, "工作");
			a.change_settings(number, false, |own| own.glass_material = Some(GlassStyle { glow: 100, ..ice() }));
			a.restyle();
			portrait(a, "工作", "动效-选中冰晶")
		}),
		// 五线谱。
		act("打开五线谱装饰", |a| {
			a.select(None, false);
			change(a, |s| {
				(s.staff_in_title_bar, s.bar_lines_between_tabs, s.staff_behind_icons) = (true, true, true);
				s.default_opacity = 0.6;
				s.set_effect(BackgroundEffect::Translucent);
			})
		}),
		check("画上了", |a| !a.dirty, 1.0),
		act("单个分区的存两张", |a| {
			portrait(a, "工作", "装饰-单个")?;
			portrait(a, "映射", "装饰-映射")
		}),
		act("合成标签组", |a| {
			let from = title(a, "后一个");
			let to = onto(a);
			pull(a, from, to)?;
			let_go(a)
		}),
		check("合进去了", |a| fence(a, "映射").tabs.len() == 2 && calm(a), 2.0),
		act("标签页的存一张，再靠左", |a| {
			portrait(a, "映射", "装饰-标签")?;
			change(a, |s| s.tabs_fill_width = false)
		}),
		Step::Wait(0.3),
		act("存一张，再靠右", |a| {
			portrait(a, "映射", "装饰-标签靠左")?;
			change(a, |s| s.tab_alignment = TabAlignment::Right)
		}),
		Step::Wait(0.3),
		act("存一张，换成浅色，标题栏换到左边", |a| {
			portrait(a, "映射", "装饰-标签靠右")?;
			change(a, |s| {
				s.default_color = "#F5F5F5".to_owned();
				s.tabs_fill_width = true;
				s.fences.iter_mut().find(|f| f.title == "工作").expect("在").roll_edge = RollEdge::Left;
			})
		}),
		Step::Wait(0.3),
		act("浅色的存两张", |a| {
			portrait(a, "映射", "装饰-浅色")?;
			portrait(a, "工作", "装饰-竖放")
		}),
		act("改回玻璃，关掉装饰", |a| {
			change(a, |s| {
				(s.staff_in_title_bar, s.bar_lines_between_tabs, s.staff_behind_icons) = (false, false, false);
				s.default_color = "#1E1E1E".to_owned();
				s.set_effect(BackgroundEffect::LiquidGlass);
			})
		}),
		// 画质和省着用的时候。
		check("平时每秒 60 次", |a| rate(a) == (Detail::Full, 60), 1.0),
		act("有全屏的程序", |a| {
			a.restraint.pretend = Some((true, false));
			a.dirty = true;
			Ok(())
		}),
		check("降到每秒 15 次", |a| rate(a) == (Detail::Full, 15), 1.0),
		act("鼠标移进来", |a| {
			CHANGES.set((0, Look::default()));
			let point = empty(a, "工作");
			send(a, WM_MOUSEMOVE, point)
		}),
		check("真的画得少", |a| {
			let (mut count, before) = CHANGES.get();
			let next = look(a, "工作");
			count += u32::from(next != before);
			CHANGES.set((count, next));
			// 移入的光和回弹共半秒多。
			next.hover == 1.0 && calm(a) && (4..=14).contains(&count)
		}, 3.0),
		act("画质里选了停住", |a| {
			leave(a)?;
			change(a, |s| (s.glass_quality.fullscreen, s.glass_quality.saver) = (2, 2))
		}),
		check("不做动效", |a| rate(a).0 == Detail::Still && calm(a), 1.0),
		act("鼠标移进来，再新建一个分区", |a| {
			let point = empty(a, "工作");
			send(a, WM_MOUSEMOVE, point)?;
			a.run(Command::New(Fresh::Empty, 0, None))
		}),
		check("玻璃是静止的样子", |a| {
			let still = |f: &crate::screen::Fence| f.look.hover == 0.0 && f.look.travel == [0.0; 4] && f.look.elastic == [0.0; 4];
			count(a) as u64 > NOTED.get() && !a.dirty && a.screens[0].fences.iter().all(still)
		}, 1.0),
		act("换成省电", |a| {
			a.key(crate::keys::Key::Escape, Mods::default())?;
			a.restraint.pretend = Some((false, true));
			change(a, |s| s.glass_quality = GlassQuality::STANDARD)
		}),
		check("也降到每秒 15 次", |a| rate(a) == (Detail::Full, 15), 1.0),
		act("用户把动画关了", |a| {
			a.restraint.pretend = Some((false, false));
			a.ambience.animations = false;
			a.dirty = true;
			Ok(())
		}),
		check("也不做动效", |a| rate(a).0 == Detail::Still, 1.0),
		act("恢复", |a| {
			a.ambience.animations = true;
			a.restraint.pretend = None;
			a.dirty = true;
			Ok(())
		}),
		// 停止取景。
		act("外观菜单里选停止取景", |a| {
			leave(a)?;
			let point = empty(a, "工作");
			choose(a, point, "choose:停止取景")
		}),
		check("记进配置", |a| !a.auto_capture() && !saved(a).glass_auto_capture, 3.0),
		act("再选开启自动取景", |a| {
			let point = empty(a, "工作");
			choose(a, point, "choose:开启自动取景")
		}),
		check("又开了", |a| a.auto_capture() && saved(a).glass_auto_capture, 3.0),
		act("鼠标移开", |a| leave(a)),
		Step::Quiet(4.0, 2.0),
		Step::Quit,
	]);
	steps
}

thread_local! {
	/// 样子变过几次，和上一次的样子。
	static CHANGES: std::cell::Cell<(u32, Look)> = std::cell::Cell::new((0, Look::default()));
}

/// 第一个显示器的动效做到什么程度，每秒几次。
fn rate(app: &App) -> (Detail, i32) {
	let pace = app.restraint.pace(0);
	(pace.detail, (1.0 / pace.interval).round() as i32)
}

/// 播放动态壁纸时有全屏的程序、在省电，和停止取景以后。
pub fn film_pace() -> Vec<Step> {
	let check = Step::Check;
	let act = Step::Do;
	vec![
		act("在省电", |a| {
			a.restraint.pretend = Some((false, true));
			Ok(())
		}),
		Step::Wait(1.0),
		act("数一数送来几帧", |a| {
			NOTED.set(sent(a));
			Ok(())
		}),
		Step::Wait(1.0),
		check("每秒约 15 帧", |a| (11..=18).contains(&(sent(a) - NOTED.get())), 0.0),
		act("全屏时停住", |a| {
			a.restraint.pretend = Some((true, false));
			a.gpu.quality.fullscreen = 2;
			Ok(())
		}),
		Step::Wait(0.5),
		Step::Quiet(0.2, 1.0),
		check("还算在播放", |a| a.live_state() == State::Playing && a.screens[0].paper().is_some(), 0.0),
		act("退出全屏", |a| {
			a.restraint.pretend = None;
			a.gpu.quality.fullscreen = 1;
			Ok(())
		}),
		Step::Wait(0.5),
		act("数一数送来几帧", |a| {
			NOTED.set(sent(a));
			Ok(())
		}),
		Step::Wait(1.0),
		check("回到每秒约 60 帧", |a| (40..=70).contains(&(sent(a) - NOTED.get())), 0.0),
		act("换成浮点格式", |a| {
			a.set_hdr(true);
			Ok(())
		}),
		check("壁纸画面是浮点格式的了", |a| a.live_state() == State::Playing && a.screens[0].paper().is_some_and(|p| p.hdr), 3.0),
		act("换回来", |a| {
			a.set_hdr(false);
			Ok(())
		}),
		check("又是普通格式", |a| a.live_state() == State::Playing && a.screens[0].paper().is_some_and(|p| !p.hdr), 3.0),
	]
}

fn sent(app: &App) -> u64 {
	app.live.as_ref().map_or(0, crate::live::Live::sent)
}
