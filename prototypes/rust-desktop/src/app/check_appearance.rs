//! 在隔离桌面和替身桌面上检查外观：背景颜色、效果、边框、玻璃的留边、字体，以及外观应用到所有分区。只动自己生成的测试文件夹。

use super::check::*;
use super::check_commands::{choose, empty, yes};
use super::check_fences::*;
use super::*;
use crate::ambience::Ambience;
use crate::settings::store::BackupReason;
use crate::settings::{AppSettings, BackgroundEffect, FenceSettings, FenceView};
use crate::skin::Backdrop;

/// 单独画出来的分区放在这种颜色上，RGB，0 到 1。
const GROUND: [f32; 3] = [0.16, 0.2, 0.28];

fn change(app: &mut App, edit: impl FnOnce(&mut AppSettings)) {
	edit(&mut app.desk.as_mut().expect("检查接管时一定有").settings);
	app.restyle();
}

fn menu(app: &mut App, choice: &'static str) -> Result<()> {
	let point = empty(app, "工作");
	choose(app, point, choice)
}

/// 分区画出来以后，`at` 处的颜色，相对分区左上角。
fn pixel(app: &App, title: &str, at: Point) -> [u8; 3] {
	let (screen, fence, _) = app.locate(tab(app, title).number);
	let layer = app.screens[screen].sketch(&app.gpu, &app.painter, fence, true).expect("画得出来");
	let pixels = crate::snapshot::read(&app.gpu, &layer).expect("读得回来");
	let from = ((at.y * layer.width + at.x) * 4) as usize;
	[pixels[from + 2], pixels[from + 1], pixels[from]]
}

/// 右下角没有图标的地方。
fn corner(app: &App, title: &str) -> [u8; 3] {
	let bounds = fence(app, title).bounds;
	pixel(app, title, Point { x: bounds.width() - 30, y: bounds.height() - 30 })
}

/// 颜色盖在 `below` 上以后，和画出来的差不到两级。
fn covers(found: [u8; 3], [r, g, b, a]: [f32; 4], below: [f32; 3]) -> bool {
	let wanted = [r, g, b].map(|c| c * a);
	found.iter().zip(wanted).zip(below).all(|((&f, w), b)| (f32::from(f) - (w + b * (1.0 - a)) * 255.0).abs() < 2.0)
}

fn skin(app: &App, title: &str) -> crate::skin::Skin {
	*fence(app, title).skin()
}

fn settled_glass(app: &App) -> bool {
	!app.animating() && !app.dirty
}

pub fn prepare_appearance(root: &Path) -> Result<Takeover> {
	prepare_with(root, false, |settings| {
		settings.set_effect(BackgroundEffect::Translucent);
		settings.default_opacity = 0.5;
		settings.fences[3].members.clear();
	})
}

pub fn appearance() -> VecDeque<Step> {
	let check = Step::Check;
	let act = Step::Do;
	let mut steps = VecDeque::new();
	steps.extend(settled());
	steps.extend([
		check("映射分区列出文件", |a| names(a, "映射").len() == 4, 3.0),
		// 半透明：什么也不垫，不读壁纸。
		check("半透明只叠背景颜色", |a| skin(a, "工作").backdrop == Backdrop::Clear && covers(corner(a, "工作"), skin(a, "工作").surface, GROUND), 0.0),
		check("没有分区用玻璃和毛玻璃时不留壁纸", |a| a.screens[0].paper().is_none() && a.screens[0].backed().is_none(), 0.0),
		check("标题栏比里面暗", |a| {
			let (inside, bar) = (corner(a, "工作"), pixel(a, "工作", Point { x: 320, y: 10 }));
			bar.iter().zip(inside).all(|(b, i)| *b < i)
		}, 0.0),
		check("默认不显示边框，那一圈和里面一样", |a| skin(a, "工作").edge == skin(a, "工作").surface && pixel(a, "工作", Point { x: 0, y: 260 }) == corner(a, "工作"), 0.0),
		// 菜单。
		act("背景颜色选海军蓝", |a| menu(a, "choose:海军蓝")),
		check("颜色变了，写进配置", |a| settings(a, "工作").color.as_deref() == Some("#1E3A8A") && covers(corner(a, "工作"), [30.0 / 255.0, 58.0 / 255.0, 138.0 / 255.0, 128.0 / 255.0], GROUND), 3.0),
		check("别的分区不变", |a| settings(a, "映射").color.is_none() && covers(corner(a, "映射"), skin(a, "映射").surface, GROUND), 0.0),
		act("边框选显示", |a| {
			a.set(number(a), command::Change::Border(Some(true)));
			Ok(())
		}),
		check("边框是白的，直接盖在壁纸上", |a| covers(pixel(a, "工作", Point { x: 0, y: 260 }), [1.0, 1.0, 1.0, 56.0 / 255.0], GROUND), 1.0),
		act("存一张半透明的", |a| portrait(a, "工作", "外观-半透明")),
		act("自己挑颜色", |a| {
			a.answers.push_back(Answer::Color([0xF5, 0xF5, 0xF5]));
			menu(a, "choose:自定义颜色…")
		}),
		check("对话框从现在的颜色开始", |a| matches!(a.questions.last(), Some(Question::Color { start: [0x1E, 0x3A, 0x8A] })) && settings(a, "工作").color.as_deref() == Some("#F5F5F5"), 3.0),
		check("浅色背景用深色的字，没有影子", |a| skin(a, "工作").light && !skin(a, "工作").shadow && skin(a, "工作").ink[0] < 0.2, 0.0),
		act("存一张浅色的", |a| {
			let at = inside(a, "工作", &names(a, "工作")[0]);
			a.select(Some(at), false);
			portrait(a, "工作", "外观-浅色")
		}),
		// 系统亚克力。
		act("背景效果选系统亚克力", |a| {
			a.select(None, false);
			menu(a, "choose:系统亚克力")
		}),
		check("下面垫上一样大的窗口，不用读壁纸", |a| skin(a, "工作").backdrop == Backdrop::Acrylic && backed(a, "工作") && fence(a, "映射").acrylic().is_none() && !a.screens[0].glazed() && a.screens[0].backed().is_none(), 3.0),
		act("改圆角，再挪个地方", |a| {
			change(a, |s| s.corner_radius = 3.0);
			let bounds = fence(a, "工作").bounds;
			let index = index(a, "工作");
			a.screens[0].place(&a.painter, index, bounds.offset(30, 20), None);
			a.dirty = true;
			Ok(())
		}),
		check("圆角取最近的一档，窗口跟着挪", |a| skin(a, "工作").radius == 4.0 && backed(a, "工作"), 1.0),
		act("改回来，再让后面的标签用亚克力", |a| {
			let bounds = fence(a, "工作").bounds;
			let index = index(a, "工作");
			a.screens[0].place(&a.painter, index, bounds.offset(-30, -20), None);
			change(a, |s| {
				s.corner_radius = 8.0;
				s.fences.iter_mut().find(|f| f.title == "后一个").expect("有这个标签").set_effect(Some(BackgroundEffect::Acrylic));
			});
			Ok(())
		}),
		check("先准备好，再藏起来", |a| {
			let acrylic = fence(a, "前一个").acrylic();
			acrylic.is_some_and(|w| w.layer().is_none() && w.shown().is_none())
		}, 1.0),
		// 毛玻璃。
		act("背景效果选毛玻璃", |a| menu(a, "choose:毛玻璃")),
		check("亚克力窗口没了，垫上模糊的壁纸，玻璃用的那张不读", |a| fence(a, "工作").acrylic().is_none() && skin(a, "工作").backdrop == Backdrop::Blur && a.screens[0].backed().is_some() && a.screens[0].paper().is_none(), 3.0),
		act("存一张毛玻璃的", |a| portrait(a, "工作", "外观-毛玻璃")),
		act("换模糊程度", |a| {
			NOTED.set(a.screens[0].backed().map_or(0, |p| p as u64));
			change(a, |s| s.blur_radius = 2.0);
			Ok(())
		}),
		check("重新模糊，直接换上", |a| a.screens[0].backed().is_some_and(|p| p as u64 != NOTED.get()) && !a.screens[0].fading(), 1.0),
		act("系统说壁纸换了", |a| {
			a.wallpaper_changed();
			Ok(())
		}),
		check("新的模糊壁纸淡入", |a| a.screens[0].fading(), 2.0),
		check("淡入完就停下来", |a| !a.screens[0].fading() && settled_glass(a), 2.0),
		// 玻璃。
		act("背景效果选液态玻璃", |a| menu(a, "choose:液态玻璃")),
		check("留出投影的边，读了原样的壁纸", |a| skin(a, "工作").glass() && skin(a, "工作").margin(1.0) == 34 && a.screens[0].paper().is_some() && a.screens[0].backed().is_none(), 3.0),
		act("存一张玻璃的", |a| portrait(a, "工作", "外观-玻璃")),
		act("换一种材质", |a| {
			let number = number(a);
			a.change_settings(number, false, |own| {
				let mut glass = crate::settings::glass::GlassStyle::STANDARD;
				(glass.radius, glass.shadow_softness, glass.elevation, glass.shine, glass.accent, glass.tint, glass.tint_hue) = (24, 30, 10, 160, 0, 60, 20);
				own.glass_material = Some(glass);
				own.color = None;
			});
			a.restyle();
			Ok(())
		}),
		Step::Wait(0.1),
		check("圆角和留边跟着材质", |a| skin(a, "工作").radius == 24.0 && skin(a, "工作").margin(1.0) == 74 && a.screens[0].frame(index(a, "工作")).metrics.radius == 24.0 * a.screens[0].metrics.scale, 0.0),
		act("存一张别的材质的", |a| portrait(a, "工作", "外观-材质")),
		act("画质降到一半", |a| {
			change(a, |s| (s.glass_quality.percent, s.glass_quality.samples) = (50, 1));
			portrait(a, "工作", "外观-画质一半")
		}),
		act("画质调到最高", |a| {
			change(a, |s| (s.glass_quality.percent, s.glass_quality.samples, s.glass_quality.antialias) = (200, 3, 2));
			portrait(a, "工作", "外观-画质最高")?;
			change(a, |s| s.glass_quality = crate::settings::glass::GlassQuality::STANDARD);
			Ok(())
		}),
		act("材质改回全局的", |a| menu(a, "choose:使用全局材质")),
		check("不再单独设", |a| settings(a, "工作").glass_material.is_none() && skin(a, "工作").radius == 8.0, 3.0),
		// 系统设置。
		act("系统开了高对比度", |a| {
			a.ambience.contrast = true;
			a.restyle();
			Ok(())
		}),
		check("玻璃换成系统的窗口颜色，不透明", |a| {
			let window = a.ambience.window;
			skin(a, "工作").backdrop == Backdrop::Clear && covers(corner(a, "工作"), [window[0], window[1], window[2], 1.0], GROUND) && a.screens[0].paper().is_none()
		}, 1.0),
		act("系统关了高对比度", |a| {
			a.ambience = Ambience::read();
			a.restyle();
			Ok(())
		}),
		check("玻璃又回来了", |a| skin(a, "工作").glass() && a.screens[0].paper().is_some(), 1.0),
		// 应用到所有分区。
		act("应用到所有分区", |a| {
			NOTED.set(desk(a).backups() as u64);
			let number = number(a);
			a.change_settings(number, false, |own| (own.opacity, own.show_icon_names) = (Some(0.3), Some(false)));
			yes(a);
			menu(a, "choose:应用到所有分区…")
		}),
		check("先问过，备份了，再照搬", |a| {
			let alike = |f: &FenceSettings| f.effect() == Some(BackgroundEffect::LiquidGlass) && (f.opacity, f.border, f.show_icon_names) == (Some(0.3), Some(true), Some(false));
			let asked = matches!(a.questions.last(), Some(Question::Message { text, .. }) if text.contains("其他 3 个分区"));
			asked && desk(a).backups() as u64 == NOTED.get() + 1 && desk(a).settings.fences.iter().all(alike) && skin(a, "映射").glass()
		}, 3.0),
		check("备份注明了原因", |a| desk(a).last_backup() == Some(BackupReason::ApplyAppearance), 0.0),
		// 字体。
		act("字号改成 16，换成详细信息", |a| {
			let line = a.screens[0].metrics.line;
			NOTED.set(line as u64);
			change(a, |s| {
				(s.fence_font_size, s.desktop_font_size, s.follow_text_scale) = (16.0, 16.0, false);
				s.fences.iter_mut().for_each(|f| f.show_icon_names = None);
				s.fences[1].view = FenceView::Details;
			});
			Ok(())
		}),
		check("行变高，几列变宽", |a| {
			let style = fence(a, "映射").style();
			a.screens[0].metrics.line as u64 > NOTED.get() && a.screens[0].metrics.line == (a.painter.fence_line() * a.screens[0].metrics.scale - 0.01).ceil() as i32 && style.columns[0] > 150.0 && style.columns[1] == (110.0_f32 * 16.0 / 12.0).ceil()
		}, 1.0),
		check("散放图标的名称也变大", |a| a.screens[0].loose.look().line == 21.0, 0.0),
		act("存两张大字的", |a| {
			portrait(a, "映射", "外观-大字详细信息")?;
			portrait(a, "工作", "外观-大字图标")
		}),
		act("换一种字体", |a| {
			change(a, |s| s.fence_font_family = Some("Consolas".to_owned()));
			Ok(())
		}),
		check("行高按新字体算", |a| a.screens[0].metrics.line as f32 <= (1.18 * 16.0 * a.screens[0].metrics.scale).ceil() && a.screens[0].metrics.line > 16, 1.0),
		act("字体改回来", |a| {
			change(a, |s| (s.fence_font_family, s.fence_font_size, s.desktop_font_size) = (None, 12.0, 12.0));
			Ok(())
		}),
		check("行高也回来了", |a| a.screens[0].metrics.line as u64 == NOTED.get(), 1.0),
		act("背景越淡内容也越淡", |a| {
			change(a, |s| s.content_follows_opacity = true);
			portrait(a, "工作", "外观-内容变淡")
		}),
		act("藏起来的文件图标变淡", |a| {
			change(a, |s| s.content_follows_opacity = false);
			let (screen, fence, _) = a.locate(tab(a, "工作").number);
			a.screens[screen].fences[fence].tab_mut().group.items[0].faint = true;
			portrait(a, "工作", "外观-隐藏的文件")
		}),
		Step::Quiet(4.0, 2.0),
		Step::Quit,
	]);
	steps
}

/// 垫着亚克力，和分区一样大。
fn backed(app: &App, title: &str) -> bool {
	let f = fence(app, title);
	f.acrylic().is_some_and(|a| a.shown() == Some((f.visible(), 255)))
}

fn number(app: &App) -> usize {
	tab(app, "工作").number
}
