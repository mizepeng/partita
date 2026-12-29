//! 在隔离桌面上检查浮在应用上面的液态玻璃：什么时候透出屏幕画面，什么时候换回壁纸，HDR 显示器的浮点格式画出来对不对。
//!
//! 隔离桌面取不到画面，也不能取真实的屏幕，屏幕画面用生成的斜条纹代替。取景本身由 `mirror.rs` 里单独跑的测试看。

use super::check::*;
use super::check_fences::*;
use super::check_layers::{click_exposed, cover, open_window};
use super::check_peek::toggle;
use super::*;
use crate::settings::BackgroundEffect;

/// 一个分区的名称，和它范围以内的像素。
type Shot = (&'static str, Vec<[u8; 4]>);

thread_local! {
	/// 记下的画面。
	static KEPT: RefCell<Vec<Shot>> = const { RefCell::new(Vec::new()) };
}

pub fn prepare_aloft(root: &Path) -> Result<Takeover> {
	prepare_with(root, false, |settings| {
		settings.set_effect(BackgroundEffect::LiquidGlass);
		// 和「前一个」在一起、平时不露出来的那个设了密码。
		settings.fences[3].password_locked = true;
		settings.fence_lock_password = Some(crate::password::hash("只供检查"));
	})
}

/// 一个分区现在画成的样子，不含圆角以外的部分。
fn part(app: &App, title: &str) -> Result<Vec<[u8; 4]>> {
	let s = &app.screens[0];
	let area = fence(app, title).visible().offset(-s.area.left, -s.area.top).inflate(-12);
	let pixels = snapshot::read(&app.gpu, &s.compose(&app.gpu, &app.painter)?)?;
	let pixels = pixels.as_chunks::<4>().0;
	Ok((area.top..area.bottom).flat_map(|y| (area.left..area.right).map(move |x| (y * s.area.width() + x) as usize)).map(|i| pixels[i]).collect())
}

fn keep(app: &App, title: &'static str) -> Result<()> {
	let now = part(app, title)?;
	KEPT.with_borrow_mut(|kept| {
		kept.retain(|k| k.0 != title);
		kept.push((title, now));
	});
	Ok(())
}

/// 和记下的比：平均每个通道差多少，差得明显的像素占几成。
fn against(app: &App, title: &str) -> (f64, f64) {
	let now = part(app, title).unwrap_or_default();
	KEPT.with_borrow(|kept| {
		let before = &kept.iter().find(|k| k.0 == title).expect("记过").1;
		if before.len() != now.len() || now.is_empty() {
			return (255.0, 1.0);
		}
		let worst = |a: &[u8; 4], b: &[u8; 4]| a.iter().zip(b).map(|(a, b)| a.abs_diff(*b)).max().unwrap_or(0);
		let total: u64 = before.iter().flatten().zip(now.iter().flatten()).map(|(a, b)| u64::from(a.abs_diff(*b))).sum();
		let far = before.iter().zip(&now).filter(|(a, b)| worst(a, b) > 12).count();
		(total as f64 / (now.len() * 3) as f64, far as f64 / now.len() as f64)
	})
}

fn same(app: &App, title: &str) -> bool {
	against(app, title) == (0.0, 0.0)
}

/// 贴着桌面的、盖住应用的两层各透出什么：空的是壁纸，不然是屏幕画面，后一项是不是浮点格式。
fn through(app: &App) -> [Option<bool>; 2] {
	[false, true].map(|front| app.screens[0].aloft(front).map(|p| p.hdr))
}

/// 分区玻璃底下要自己画出来几层。
fn layers(app: &App, title: &str) -> usize {
	let s = &app.screens[0];
	s.beneath(&s.visible(), index(app, title)).len()
}

const WALLPAPER: [Option<bool>; 2] = [None, None];
const APPS: [Option<bool>; 2] = [None, Some(false)];

pub fn aloft() -> VecDeque<Step> {
	let check = Step::Check;
	let act = Step::Do;
	let calm = || Step::Check("动效都做完了", |a| !a.flying() && !a.animating(), 5.0);
	let mut steps = VecDeque::new();
	steps.extend(settled());
	steps.extend([
		check("贴着桌面时透出壁纸，不取屏幕", |a| through(a) == WALLPAPER && a.screens[0].fences.iter().all(|f| f.skin().glass()), 1.0),
		act("鼠标放在空白处，打开一个应用盖住分区", |a| {
			pointer::HELD.set(Some(blank(a)));
			let floor = unsafe { windows::Win32::UI::WindowsAndMessaging::FindWindowW(w!("PartitaFloor"), None)? };
			let _ = unsafe { ShowWindow(floor, SW_HIDE) };
			open_window(cover(a))
		}),
		Step::Wait(0.5),
		calm(),
		act("记下透出壁纸的样子", |a| keep(a, "工作").and_then(|()| keep(a, "映射"))),
		act("点分区露出来的地方", |a| click_exposed(a)),
		check("浮起来，这一层改成透出屏幕画面，贴着桌面的还是壁纸", |a| fence(a, "工作").lifted && through(a) == APPS && a.screens[0].aloft(true).is_some_and(|p| p.screen), 1.0),
		Step::Wait(0.7),
		calm(),
		act("存图", |a| portrait(a, "工作", "浮起")),
		check("画面跟着变了，贴着桌面的分区没有变", |a| against(a, "工作").1 > 0.3 && same(a, "映射"), 0.0),
		// 叠放。
		act("把另一个分区挪到它下面", |a| {
			let (under, r) = (index(a, "映射"), fence(a, "工作").bounds);
			let at = fence(a, "映射").bounds;
			a.screens[0].place(&a.painter, under, Rect::new(r.right - 200, r.top + 60, at.width(), at.height()), None);
			a.keep_layout();
			a.dirty = true;
			Ok(())
		}),
		check("那个分区已经在屏幕画面里，不再叠一次", |a| layers(a, "工作") == 0, 0.5),
		// HDR。挪过来以后，旁边的玻璃也要跟着变一点，等它变完再记。
		Step::Wait(0.3),
		calm(),
		act("记下普通格式的样子，改用浮点格式", |a| {
			keep(a, "工作")?;
			a.set_hdr(true);
			Ok(())
		}),
		check("取的是浮点格式的画面", |a| through(a) == [None, Some(true)], 1.0),
		calm(),
		act("存图", |a| portrait(a, "工作", "浮起-浮点格式")),
		check("画出来和普通格式的几乎一样", |a| {
			let (mean, far) = against(a, "工作");
			log(format_args!("浮点格式和普通格式平均差 {mean:.2}/255，差得明显的像素占 {:.1}%", far * 100.0));
			mean < 2.0
		}, 0.0),
		act("改回普通格式", |a| {
			a.set_hdr(false);
			Ok(())
		}),
		check("换回来，和原来一样", |a| through(a) == APPS && same(a, "工作"), 1.0),
		// 不能取的时候。
		act("关掉自动取景", |a| {
			a.set_auto_capture(false);
			Ok(())
		}),
		check("还浮着，但是透出壁纸，下面那个分区要自己叠", |a| fence(a, "工作").lifted && through(a) == WALLPAPER && layers(a, "工作") == 1, 1.0),
		act("再打开", |a| {
			a.set_auto_capture(true);
			Ok(())
		}),
		check("又透出屏幕画面", |a| through(a) == APPS, 1.0),
		act("露出锁着的标签", |a| {
			let (screen, fence, tab) = a.locate(tab(a, "后一个").number);
			a.switch_tab(screen, fence, tab);
			Ok(())
		}),
		check("有分区锁着就不取，那个分区可能就在下面", |a| fence(a, "后一个").tab().sealed && through(a) == WALLPAPER, 1.0),
		act("换回去", |a| {
			let (screen, fence, tab) = a.locate(tab(a, "前一个").number);
			a.switch_tab(screen, fence, tab);
			Ok(())
		}),
		check("又透出屏幕画面", |a| through(a) == APPS, 1.0),
		act("打开隐私模式", |a| {
			a.set_privacy(true);
			Ok(())
		}),
		check("不取", |a| through(a) == WALLPAPER, 1.0),
		act("关掉隐私模式", |a| {
			a.set_privacy(false);
			Ok(())
		}),
		act("点分区露出来的地方", |a| if fence(a, "工作").lifted { Ok(()) } else { click_exposed(a) }),
		check("又透出屏幕画面", |a| fence(a, "工作").lifted && through(a) == APPS, 1.0),
		// 放回去。
		act("按 Esc", |a| a.key(crate::keys::Key::Escape, Mods::default())),
		check("放回桌面，换回壁纸", |a| !fence(a, "工作").lifted && through(a) == WALLPAPER, 0.5),
		// 速览。
		act("按速览的快捷键", toggle),
		check("整层都在应用上面，透出屏幕画面", |a| a.peeking.is_some() && through(a) == [Some(false), None], 1.0),
		Step::Wait(0.3),
		act("把鼠标移到分区上", |a| {
			let at = middle(fence(a, "映射").visible());
			pointer::HELD.set(Some(at));
			send(a, WM_MOUSEMOVE, at)
		}),
		check("这个分区盖住搜索框，单独取它下面的", |a| fence(a, "映射").lifted && through(a) == [Some(false), Some(false)], 1.0),
		act("再按一次", toggle),
		check("退出速览，都换回壁纸", |a| a.peeking.is_none() && through(a) == WALLPAPER, 1.0),
		Step::Wait(1.0),
		Step::Quit,
	]);
	steps
}
