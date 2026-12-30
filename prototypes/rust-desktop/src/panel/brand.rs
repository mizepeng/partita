//! 欢迎语的页眉：程序图标后面一行五线谱，音符和小节线从右往左一直移动。和 WPF 版 `Views/StaffDecoration.cs` 的 `WelcomeStaff` 一样。

use std::cell::Cell;
use std::rc::Rc;

use windows::Win32::UI::WindowsAndMessaging::{IMAGE_ICON, LR_DEFAULTCOLOR, LoadImageW};
use windows::core::{PCWSTR, Result};

use crate::ambience::Ambience;
use crate::helper;
use crate::metrics::now;
use crate::ui::*;

/// 线距。
const GAP: f32 = 6.0;
/// 一小节多宽，里面有两个音符。
const MEASURE: f32 = 60.0;
/// 各个音符在从下往上第几个间，八个一循环。
const MELODY: [u8; 8] = [0, 1, 2, 3, 3, 2, 1, 0];
/// 八个音符排开多宽，移过这么远就和原来一样。
const LOOP: f32 = MEASURE / 2.0 * 8.0;
/// 移过一个循环要几秒，每拍一个音符，每分钟 115 拍。
const PERIOD: f64 = 60.0 / 115.0 * 8.0;
/// 先停多久，再用多久从静止加到匀速。刚打开时主程序还在忙，慢慢起步就看不出掉帧。
const REST: f64 = 0.8;
const PICK_UP: f64 = 1.2;
/// 两头渐隐多长。
const FADE: f32 = 32.0;
/// 音符的边长是线距的几倍，圆角是边长的几倍，照程序图标。
const NOTE: f32 = 36.0 / 28.0;
const CORNER: f32 = 10.0 / 36.0;

/// 打开 `seconds` 秒以后往左移了多远，不超过一个循环。
fn moved(seconds: f64) -> f32 {
	let speed = f64::from(LOOP) / PERIOD;
	let distance = match seconds - REST {
		t if t <= 0.0 => 0.0,
		t if t < PICK_UP => speed * t * t / PICK_UP / 2.0,
		t => speed * (t - PICK_UP / 2.0),
	};
	(distance % f64::from(LOOP)) as f32
}

/// 横着的 `x` 处有多不透明。
fn seen(x: f32, width: f32) -> f32 {
	(x.min(width - x) / FADE).clamp(0.0, 1.0)
}

/// 程序图标，从本程序的资源里取。
pub fn icon() -> Result<Rc<Picture>> {
	const SIDE: i32 = 128;
	let picture = unsafe {
		let instance = windows::Win32::System::LibraryLoader::GetModuleHandleW(None)?;
		let icon = LoadImageW(Some(instance.into()), PCWSTR(std::ptr::without_provenance(1)), IMAGE_ICON, SIDE, SIDE, LR_DEFAULTCOLOR)?;
		helper::take_icon(windows::Win32::UI::WindowsAndMessaging::HICON(icon.0))?
	};
	Ok(Rc::new(Picture::new(picture.width as u32, picture.height as u32, picture.pixels)))
}

/// 移动的五线谱，从第一次画出来开始算时间。
pub struct Staff {
	icon: Option<Rc<Picture>>,
	started: Rc<Cell<Option<f64>>>,
	/// 系统关了动画就停着不动。
	pub moving: bool,
}

impl Staff {
	pub fn new() -> Self {
		Self { icon: icon().ok(), started: Rc::default(), moving: Ambience::read().animations }
	}

	pub fn header<T>(&self) -> Node<T> {
		let (started, moving) = (self.started.clone(), self.moving);
		let staff = sketch(
			0.0,
			26.0,
			Rc::new(move |c: &Canvas, area: Area| {
				let at = now();
				let start = started.get().unwrap_or(at);
				started.set(Some(start));
				draw(c, area, if moving { moved(at - start) } else { 0.0 })
			}),
		);
		let icon = self.icon.clone().map_or_else(|| space(48.0, 48.0), |i| picture(i, 48.0, 48.0));
		row(vec![icon, staff.fill().margin(12.0, 0.0, 0.0, 0.0)]).margin(0.0, 0.0, 0.0, 14.0)
	}
}

fn draw(c: &Canvas, area: Area, moved: f32) -> Result<()> {
	let center = area.y + area.height / 2.0;
	let ink = |a: f32| {
		let [r, g, b, _] = c.palette.text;
		[r, g, b, a]
	};
	let hair = 1.0 / c.scale();
	for i in -2..=2_i8 {
		c.fill(Area::new(area.x, c.snap(center + f32::from(i) * GAP - hair / 2.0), area.width, hair), 0.0, ink(0.16));
	}
	// 上下多留一点，不裁到音符边缘。
	c.clipped(Area { y: area.y - 4.0, height: area.height + 8.0, ..area }, || {
		let size = c.snap(GAP * NOTE).max(hair);
		let count = ((area.width + LOOP * 2.0) / (MEASURE / 2.0)).ceil() as usize;
		for i in 0..count {
			let middle = MEASURE / 4.0 + i as f32 * MEASURE / 2.0;
			let space = f32::from(MELODY[i % MELODY.len()]);
			let left = c.snap(middle - GAP * NOTE / 2.0) - moved;
			let block = Area::new(area.x + left, c.snap(center + (1.5 - space) * GAP - size / 2.0), size, size);
			// 每一块自己从左到右变淡，和整条盖一层渐隐一样。
			let tone = |x: f32| ink(0.4 * seen(x, area.width));
			if left > -size && left < area.width {
				c.float(block, size * CORNER, &[(0.0, tone(left)), (1.0, tone(left + size))])?;
			}
			let right = c.snap(middle + MEASURE / 4.0) - moved;
			if i % 2 == 1 && right > 0.0 && right < area.width {
				let top = c.snap(center - GAP * 2.0 - hair / 2.0);
				let tone = ink(0.24 * seen(right, area.width));
				c.float(Area::new(area.x + right - hair, top, hair, GAP * 4.0 + hair), 0.0, &[(0.0, tone), (1.0, tone)])?;
			}
		}
		Ok(())
	})
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn notes_start_slowly_and_then_keep_pace() {
		assert_eq!([moved(0.0), moved(REST)], [0.0, 0.0]);
		let speed = LOOP / PERIOD as f32;
		let near = |a: f32, b: f32| assert!((a - b).abs() < 0.01, "{a} {b}");
		// 匀加速走过的是匀速的一半，接上匀速时没有跳。
		near(moved(REST + PICK_UP), speed * PICK_UP as f32 / 2.0);
		near(moved(REST + PICK_UP - 1e-6), moved(REST + PICK_UP));
		near(moved(3.0) - moved(2.5), speed * 0.5);
		// 一个循环以后回到原样。
		near(moved(3.0 + PERIOD), moved(3.0));
		assert!((0..200).all(|i| (0.0..LOOP).contains(&moved(f64::from(i) * 0.37))));
	}

	#[test]
	fn both_ends_fade() {
		assert_eq!([seen(0.0, 300.0), seen(16.0, 300.0), seen(150.0, 300.0), seen(284.0, 300.0), seen(310.0, 300.0)], [0.0, 0.5, 1.0, 0.5, 0.0]);
	}
}
