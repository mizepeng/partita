//! 在桌面空白处框出一块地方，松开以后可以在那里新建分区。规则与 WPF 版 `FenceManager.OnBandFinished` 一致。

use windows::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VIRTUAL_KEY, VK_ESCAPE, VK_LBUTTON, VK_RBUTTON};

use super::command::{Manner, Offer, open};
use super::fences::{Fresh, TEMPLATES};
use super::*;
use crate::desktop::layout::Monitor;
use crate::entries::Entry;
use crate::menu::Subject;
use crate::placement::{dock, monitor_of};

/// 框得比这还小多半是手滑，DIP。
const SMALLEST: (f32, f32) = (60.0, 40.0);

/// 新分区至少这么大，DIP。
const LEAST: (f32, f32) = (160.0, 100.0);

/// 等着松开 Alt 时隔这么久看一次。
const EVERY: f64 = 0.03;

/// 菜单离选框的右边这么远，像素。
const GAP: i32 = 2;

/// 框好了，正等着松开 Alt 或者正弹着菜单。
pub(super) struct Drawing {
	band: Rect,
	/// 新分区放在第几个显示器的哪里。
	screen: usize,
	at: Rect,
	/// 一起框住的散放图标，要收进新的分区。
	keys: Vec<String>,
	/// 弹出了第几个菜单，还没弹出时为空。
	menu: Option<u64>,
	/// 下次看 Alt 松开没有的时刻。
	due: f64,
}

/// 新分区放在哪里：太小的放大，离工作区边缘很近的贴过去。
fn place(band: Rect, monitor: &Monitor) -> Option<Rect> {
	let size = |dip: f32| (dip * monitor.scale) as i32;
	if (band.width() as f32) < SMALLEST.0 * monitor.scale || (band.height() as f32) < SMALLEST.1 * monitor.scale {
		return None;
	}
	let grown = Rect { right: band.left + band.width().max(size(LEAST.0)), bottom: band.top + band.height().max(size(LEAST.1)), ..band };
	Some(dock(grown, monitor.work, monitor.scale))
}

impl App {
	/// 左键在桌面上框完了。`alt` 是按着 Alt 松开的。
	pub(super) fn drawn(&mut self, band: Rect, alt: bool) -> Result<()> {
		if !alt && self.choose_in(band) {
			return Ok(());
		}
		if !self.desk.as_ref().is_some_and(|d| d.settings.draw_to_create && d.settled()) {
			return Ok(());
		}
		let icons = self.screens.iter().flat_map(|s| s.loose.icons()).filter(|i| i.item.selected).filter_map(|i| i.item.path.as_ref());
		let keys: Vec<String> = icons.map(|p| p.to_string_lossy().into_owned()).collect();
		// 框住了图标多半只是想选中它们，按着 Alt 松开才算要新建。
		if !keys.is_empty() && !alt {
			return Ok(());
		}
		let monitors = self.monitors();
		let Some((screen, at)) = monitor_of(&monitors, band).and_then(|i| Some((i, place(band, &monitors[i])?))) else {
			return Ok(());
		};
		self.drawing = Some(Drawing { band, screen, at, keys, menu: None, due: 0.0 });
		// 菜单弹着的时候松开 Alt，系统会把它关掉，所以选框先留在原处等着。
		self.outline(Some(band))?;
		self.tend_drawing().map(|_| ())
	}

	/// 选框留在这里，空的是收起。
	fn outline(&mut self, band: Option<Rect>) -> Result<()> {
		for screen in &mut self.screens {
			self.dirty |= screen.show_marquee(&self.gpu, None, band.and_then(|b| b.intersect(screen.area)))?;
		}
		Ok(())
	}

	pub(super) fn stop_drawing(&mut self) -> Result<()> {
		if self.drawing.take().is_some() { self.outline(None) } else { Ok(()) }
	}

	/// 松开 Alt 以后弹出菜单，中间按了鼠标或者 Esc 就算了。返回下次要看的时刻。
	pub(super) fn tend_drawing(&mut self) -> Result<Option<f64>> {
		let Some(drawing) = self.drawing.as_mut().filter(|d| d.menu.is_none()) else {
			return Ok(None);
		};
		if now() < drawing.due {
			return Ok(Some(drawing.due));
		}
		let isolated = self.isolated;
		let down = |key: VIRTUAL_KEY| !isolated && unsafe { GetAsyncKeyState(i32::from(key.0)) } < 0;
		let alt = if isolated { self.held.alt } else { down(VK_MENU) };
		if [VK_LBUTTON, VK_RBUTTON, VK_ESCAPE].into_iter().any(down) {
			self.stop_drawing()?;
			return Ok(None);
		}
		if alt {
			drawing.due = now() + EVERY;
			return Ok(Some(drawing.due));
		}
		let (screen, at, keys) = (drawing.screen, drawing.at, std::mem::take(&mut drawing.keys));
		let corner = Point { x: drawing.band.right + GAP, y: drawing.band.bottom };
		let mut offer = Offer::default();
		let smart = TEMPLATES.iter().enumerate().map(|(i, t)| offer.item((t.title)(), Command::New(Fresh::Smart(i), screen, Some(at)))).collect();
		let entries = vec![
			Entry { main: true, ..offer.item(text::draw_fence(), Command::Draw(screen, at, keys)) },
			offer.item(text::draw_portal_fence(), Command::New(Fresh::Folder, screen, Some(at))),
			open(text::draw_smart_fence(), smart),
		];
		let before = self.popped;
		self.show_menu(Subject::Own, offer.finish(entries), corner, Manner { above: true, ..Default::default() });
		match (&mut self.drawing, self.popped) {
			(Some(drawing), Some(menu)) if self.popped != before => drawing.menu = Some(menu),
			// 菜单没有弹出来。
			_ => self.stop_drawing()?,
		}
		Ok(None)
	}

	/// 菜单关了，选框也收起。
	pub(super) fn drawing_closed(&mut self, menu: u64) -> Result<()> {
		if self.drawing.as_ref().is_some_and(|d| d.menu == Some(menu)) { self.stop_drawing() } else { Ok(()) }
	}

	/// 在框好的地方建一个分区，框住的图标收进去。
	pub(super) fn create_drawn(&mut self, screen: usize, at: Rect, keys: &[String]) -> Result<()> {
		let Some(desk) = &self.desk else {
			return Ok(());
		};
		let title = fences::unique_title(&desk.settings, text::new_fence_title());
		let number = self.create_fence(crate::settings::FenceSettings { title, ..Default::default() }, screen, Some(at))?;
		if !keys.is_empty() {
			self.assign(Some(number), keys, None);
		}
		self.edit_title(number)
	}
}

#[cfg(test)]
mod tests {
	use super::*;

	const DISPLAY: Monitor = Monitor { area: Rect::new(0, 0, 2000, 1000), work: Rect::new(0, 0, 2000, 960), scale: 2.0 };

	#[test]
	fn small_bands_are_slips() {
		assert_eq!(place(Rect::new(500, 300, 100, 200), &DISPLAY), None);
		assert_eq!(place(Rect::new(500, 300, 200, 70), &DISPLAY), None);
	}

	#[test]
	fn the_new_fence_is_large_enough_and_docks() {
		// 最小 160×100 DIP，这里是 320×200 像素。
		assert_eq!(place(Rect::new(500, 300, 140, 100), &DISPLAY), Some(Rect::new(500, 300, 320, 200)));
		// 离左边和下边不到 24 DIP，整个挪过去。
		assert_eq!(place(Rect::new(40, 500, 600, 430), &DISPLAY), Some(Rect::new(0, 530, 600, 430)));
		assert_eq!(place(Rect::new(100, 500, 540, 400), &DISPLAY), Some(Rect::new(100, 500, 540, 400)));
	}
}
