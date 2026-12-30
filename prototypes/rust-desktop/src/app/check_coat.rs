//! 在隔离桌面上检查设置窗口自己的外观：四种背景、跟随全局、标题栏的按钮、下拉列表和各种不能用玻璃的时候。
//!
//! 窗口底下用生成的彩色条纹代替壁纸和屏幕画面，不取用户的桌面。

use super::check::*;
use super::check_lost::{keep, kept, spoil};
use super::check_settings::{finds, look, now as current, pick, probe, shows, tap};
use super::*;
use crate::settings::{AppSettings, BackgroundEffect};
use crate::text::settings::{self as t, Page};
use crate::ui::window::{Probe, Stroke};

pub fn prepare_coat(root: &Path) -> Result<Takeover> {
	prepare_with(root, false, |settings| settings.fences[3].members.clear())
}

/// 主程序这边直接改配置，窗口要跟着变。
fn set(app: &mut App, change: impl FnOnce(&mut AppSettings)) -> Result<()> {
	let Some(desk) = &mut app.desk else {
		return Ok(());
	};
	let old = desk.settings.clone();
	change(&mut desk.settings);
	app.settings_changed(&old);
	app.received += 1;
	look(app)
}

/// 要求存图时存一张，再看一眼。
fn shot(app: &mut App, name: &str) -> Result<()> {
	if let Some(folder) = app.sketches.clone() {
		probe(app, Probe::Sketch(folder.join(format!("外观-{name}.png"))))?;
	}
	look(app)
}

/// 窗口说自己底下是什么样。
fn wears(app: &App, wanted: &str) -> bool {
	finds(app, |l| l.starts_with("底下：") && l.contains(wanted))
}

fn hinted(app: &App, words: &str) -> bool {
	shows(app, &format!("文字：{words}"))
}

/// 没有一行是这句话。只看最后一次看到的样子。
fn silent(app: &App, words: &str) -> bool {
	app.replies.iter().rev().find(|r| r.contains('\n')).is_some_and(|r| !r.contains(words))
}

fn background(app: &mut App, effect: BackgroundEffect) -> Result<()> {
	pick(app, t::settings_background(), text::effect_name(effect, false))?;
	look(app)
}

pub fn window_looks() -> VecDeque<Step> {
	let check = Step::Check;
	let act = Step::Do;
	let mut steps = VecDeque::new();
	steps.extend(settled());
	steps.extend([
		act("打开外观页", |a| {
			a.open_settings(Some(Page::Appearance));
			look(a)
		}),
		check("默认是实色，圆角 8，没有系统的边框", |a| wears(a, "没有画面 圆角 8") && finds(a, |l| l == "系统的边框：0×0 有影子"), 5.0),
		check("有自己画的标题栏按钮", |a| shows(a, &format!("{}：按钮", t::minimize_window())) && shows(a, &format!("{}：按钮", t::maximize_window())), 2.0),
		act("存一张", |a| shot(a, "默认")),
		check("没有说明", |a| silent(a, t::settings_solid_hint()) && silent(a, t::settings_glass_hint()), 2.0),
		// 四种背景。
		act("半透明", |a| background(a, BackgroundEffect::Translucent)),
		check("记下了，底下没有画面", |a| current(a).settings_background == Some(BackgroundEffect::Translucent) && wears(a, "没有画面"), 2.0),
		act("存一张", |a| shot(a, "半透明")),
		act("亚克力", |a| background(a, BackgroundEffect::Acrylic)),
		check("垫系统的亚克力", |a| wears(a, "系统亚克力"), 2.0),
		act("毛玻璃", |a| background(a, BackgroundEffect::Blur)),
		check("垫静态的画面，说明是壁纸", |a| wears(a, "静态画面") && hinted(a, t::settings_blur_hint()), 2.0),
		act("存一张", |a| shot(a, "毛玻璃")),
		act("液态玻璃", |a| background(a, BackgroundEffect::LiquidGlass)),
		check("没有动态壁纸时折射静态的画面", |a| wears(a, "静态画面") && hinted(a, t::settings_glass_hint()), 2.0),
		act("存一张", |a| shot(a, "液态玻璃")),
		act("窗口的显卡设备丢了", |a| spoil(a, true)),
		Step::Wait(0.3),
		act("看一眼", look),
		check("重建好了，底下的画面还在", |a| shows(a, "画面重建过 1 次") && wears(a, "静态画面"), 3.0),
		act("看看现在的样子", |a| keep(a, "坏了以后.png")),
		check("和原来一样", kept, 2.0),
		// 下拉列表跟着变。
		act("打开背景的下拉列表", |a| {
			tap(a, t::settings_background())?;
			shot(a, "液态玻璃-下拉")
		}),
		check("列表开着", |a| finds(a, |l| l.starts_with(&format!("{}：下拉", t::settings_background()))), 2.0),
		act("收起来，换成毛玻璃再打开", |a| {
			probe(a, Probe::Press(Stroke { code: 0x1B, ..Default::default() }))?;
			background(a, BackgroundEffect::Blur)
		}),
		check("换好了", |a| current(a).settings_background == Some(BackgroundEffect::Blur) && hinted(a, t::settings_blur_hint()), 2.0),
		act("打开列表", |a| {
			tap(a, t::settings_background())?;
			shot(a, "毛玻璃-下拉")
		}),
		Step::Wait(0.2),
		act("收起来，换成亚克力再打开", |a| {
			probe(a, Probe::Press(Stroke { code: 0x1B, ..Default::default() }))?;
			background(a, BackgroundEffect::Acrylic)
		}),
		check("换好了", |a| current(a).settings_background == Some(BackgroundEffect::Acrylic) && wears(a, "系统亚克力"), 2.0),
		act("打开列表", |a| {
			tap(a, t::settings_background())?;
			shot(a, "亚克力-下拉")
		}),
		Step::Wait(0.2),
		act("收起来，换回液态玻璃", |a| {
			probe(a, Probe::Press(Stroke { code: 0x1B, ..Default::default() }))?;
			background(a, BackgroundEffect::LiquidGlass)
		}),
		check("换好了", |a| current(a).settings_background == Some(BackgroundEffect::LiquidGlass) && wears(a, "静态画面"), 2.0),
		// 不能用玻璃的时候。
		act("开隐私模式", |a| set(a, |s| s.privacy_mode = true)),
		check("变成实色，说明为什么", |a| wears(a, "没有画面") && hinted(a, t::settings_solid_hint()), 2.0),
		act("关隐私模式，关硬件加速", |a| set(a, |s| (s.privacy_mode, s.hardware_acceleration) = (false, false))),
		check("退回半透明，说明为什么", |a| wears(a, "没有画面") && hinted(a, t::settings_fallback_hint()), 2.0),
		act("开硬件加速", |a| set(a, |s| s.hardware_acceleration = true)),
		check("玻璃回来了", |a| wears(a, "静态画面") && hinted(a, t::settings_glass_hint()), 2.0),
		// 跟随全局。
		act("全局用浅色的液态玻璃，圆角 6", |a| set(a, |s| {
			s.set_effect(BackgroundEffect::LiquidGlass);
			(s.default_color, s.default_opacity, s.corner_radius) = ("#E8ECF4".to_owned(), 0.35, 6.0);
		})),
		// 主程序自己也要读壁纸，调试版要好几秒。
		check("没有跟随，不变", |a| wears(a, "静态画面 圆角 8"), 8.0),
		act("跟随全局外观", |a| {
			tap(a, t::settings_follow())?;
			look(a)
		}),
		check("圆角跟着变，背景那一行没有了", |a| current(a).settings_follows_appearance && wears(a, "静态画面 圆角 6") && silent(a, &format!("{}：下拉", t::settings_background())), 2.0),
		act("存一张", |a| shot(a, "跟随浅色玻璃")),
		act("全局材质的圆角改成 40", |a| set(a, |s| s.glass_material.radius = 40)),
		check("最多 8，和系统画的影子一样圆", |a| wears(a, "静态画面 圆角 8"), 2.0),
		act("存一张", |a| shot(a, "跟随大圆角")),
		// 标题栏。
		act("最大化", |a| {
			tap(a, t::maximize_window())?;
			look(a)
		}),
		check("直角，按钮换成还原", |a| wears(a, "圆角 0") && shows(a, &format!("{}：按钮", t::restore_window())), 2.0),
		act("还原", |a| {
			tap(a, t::restore_window())?;
			look(a)
		}),
		check("圆角回来了", |a| wears(a, "圆角 8") && shows(a, &format!("{}：按钮", t::maximize_window())), 2.0),
		// 恢复默认，再开别的窗口。
		act("恢复这一页的默认", |a| {
			tap(a, t::reset_page_button())?;
			look(a)
		}),
		check("先问一句", |a| hinted(a, &t::reset_page_confirm(Page::Appearance)), 2.0),
		act("恢复", |a| {
			tap(a, t::reset_page_button())?;
			look(a)
		}),
		check("两项都回到默认", |a| !current(a).settings_follows_appearance && current(a).settings_background.is_none() && wears(a, "没有画面 圆角 8"), 2.0),
		act("单独选液态玻璃，打开液态玻璃编辑器", |a| {
			set(a, |s| {
				s.set_effect(BackgroundEffect::LiquidGlass);
				s.settings_background = Some(BackgroundEffect::LiquidGlass);
			})?;
			a.open_glass(None, false);
			look(a)
		}),
		check("编辑器穿着一样的外衣", |a| a.panels.len() == 2 && wears(a, "静态画面 圆角 8") && finds(a, |l| l.starts_with(&format!("{}：按钮", t::minimize_window()))), 5.0),
		act("存一张", |a| shot(a, "编辑器")),
		act("关掉编辑器，调图标的大小和间距", |a| {
			a.close_glass(|_| true);
			a.open_icons(None);
			look(a)
		}),
		check("对话框也是，不能改大小的没有最大化", |a| wears(a, "静态画面 圆角 8") && silent(a, t::maximize_window()), 5.0),
		act("存一张", |a| shot(a, "图标对话框")),
		act("关掉", |a| {
			tap(a, text::close())
		}),
		check("用标题栏的按钮关掉了", |a| a.panels.len() == 1, 2.0),
		Step::Quit,
	]);
	steps
}
