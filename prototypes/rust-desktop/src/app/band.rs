//! 框选：从桌面空白处或者分区的空白处拖出选框，碰到的图标都选中。规则与 WPF 版 `DesktopTakeover`、`FenceWindow` 一致。
//!
//! 选框出来以后每次刷新读一次鼠标，和拖动分区一样；选框由合成器拉伸，只有选中状态变了的图标才重画。

use super::*;
use crate::desktop::agent::Command;
use crate::hook::Seen;

/// 右键在桌面上松开时要由本程序接住，不然资源管理器会弹出桌面自己的菜单。松开的消息可能晚一点才到，多接这么久。
const CATCH: f64 = 0.5;

pub(super) struct Band {
	right: bool,
	/// 在哪个分区里，按标签的编号。空的是在桌面上。
	number: Option<usize>,
	from: Point,
	/// 按下时那个分区滚到了哪里。中途滚动时，起点跟着内容走。
	scroll: i32,
	/// 挪得够远，选框已经出来了。
	shown: bool,
	/// 按着 Ctrl 或 Shift 开始的，原来选中的要留着。
	before: HashSet<PathBuf>,
	/// 在框选中的分区里按下右键：松开时还能一次排好它们，拖出选框才取消选中。
	chosen: bool,
}

impl Band {
	pub(super) const fn left(&self) -> bool {
		!self.right
	}

	pub(super) const fn shown(&self) -> bool {
		self.shown
	}

	pub(super) const fn number(&self) -> Option<usize> {
		self.number
	}
}

/// 两个点之间的范围。
fn between(a: Point, b: Point) -> Rect {
	Rect { left: a.x.min(b.x), top: a.y.min(b.y), right: a.x.max(b.x), bottom: a.y.max(b.y) }
}

/// 选框碰到了这个范围。选框可以是一条线，所以不能看相交的面积。
const fn touches(band: Rect, area: Rect) -> bool {
	band.left < area.right && band.right > area.left && band.top < area.bottom && band.bottom > area.top
}

impl App {
	/// 在空白处按下，可能要框选。`number` 是在哪个分区里。
	pub(super) fn start_band(&mut self, right: bool, number: Option<usize>, from: Point, add: bool) {
		let chosen = right && !add && number.is_some_and(|n| self.is_chosen(n));
		if chosen {
			self.deselect();
		} else if !add {
			self.select(None, false);
		}
		let before = self.places().into_iter().filter(|&at| self.item(at).selected).filter_map(|at| self.item(at).path.clone()).collect();
		let scroll = number.and_then(|n| self.find_tab(n)).map_or(0, |(s, f, t)| self.screens[s].fences[f].tabs[t].scroll);
		self.focus = number;
		self.band = Some(Band { right, number, from, scroll, shown: false, before, chosen });
	}

	/// 选框已经出来了，每次刷新都要跟着鼠标变。
	pub(super) fn banding(&self) -> bool {
		self.band.as_ref().is_some_and(|b| b.shown)
	}

	/// 分区里按着空白处挪动，够远了就开始框选。
	pub(super) fn try_band(&mut self, point: Point) {
		let (dx, dy) = unsafe { (GetSystemMetrics(SM_CXDRAG), GetSystemMetrics(SM_CYDRAG)) };
		if let Some(band) = self.band.as_mut().filter(|b| b.number.is_some() && ((point.x - b.from.x).abs() >= dx || (point.y - b.from.y).abs() >= dy)) {
			band.shown = true;
			if band.chosen {
				self.clear_chosen();
			}
		}
	}

	/// 选框的另一头到了 `cursor`。
	pub(super) fn stretch(&mut self, cursor: Point) -> Result<()> {
		let Some(band) = self.band.as_ref().filter(|b| b.shown) else {
			return Ok(());
		};
		let mut found = Vec::new();
		let mut shown = Vec::new();
		match band.number {
			None => {
				let area = between(band.from, cursor);
				for (screen, s) in self.screens.iter().enumerate() {
					shown.push((screen, None, area.intersect(s.area)));
					if !s.loose.hidden() {
						found.extend(s.loose.icons().iter().enumerate().map(|(index, i)| (At { screen, home: Home::Desktop, index }, touches(area, i.closed))));
					}
				}
			}
			Some(number) => {
				let Some((screen, fence, _)) = self.find_tab(number).filter(|&(s, f, t)| self.screens[s].fences[f].active == t) else {
					self.end_band()?;
					return Ok(());
				};
				let s = &self.screens[screen];
				let (f, frame, whole) = (&s.fences[fence], s.frame(fence), s.fences[fence].whole());
				let scroll = f.tab().scroll;
				let from = Point { x: band.from.x, y: band.from.y + band.scroll - scroll };
				let view = frame.view().offset(whole.left, whole.top);
				let inside = Point { x: cursor.x.clamp(view.left, view.right), y: cursor.y.clamp(view.top, view.bottom) };
				let area = between(from, inside);
				shown.push((screen, Some(fence), area.intersect(view)));
				let local = area.offset(-whole.left, -whole.top);
				let at = |index| At { screen, home: Home::Fence(fence), index };
				found.extend((0..f.items().len()).map(|index| (at(index), touches(local, frame.face(frame.cell(&f.flow, scroll, index))))));
			}
		}
		let kept = |at: At| self.item(at).path.as_ref().is_some_and(|p| band.before.contains(p));
		let wanted: Vec<(At, bool)> = found.into_iter().map(|(at, hit)| (at, hit || kept(at))).collect();
		for (at, selected) in wanted {
			self.set_selected(at, selected);
		}
		for (screen, fence, area) in shown {
			self.dirty |= self.screens[screen].show_marquee(&self.gpu, fence, area)?;
		}
		Ok(())
	}

	/// 收起选框，不管选中了什么。返回原来的样子。
	pub(super) fn end_band(&mut self) -> Result<Option<Band>> {
		let band = self.band.take();
		if let Some(band) = &band {
			for screen in &mut self.screens {
				self.dirty |= screen.show_marquee(&self.gpu, None, None)?;
			}
			if band.number.is_some() && !self.isolated {
				let _ = unsafe { ReleaseCapture() };
			}
		}
		Ok(band)
	}

	/// 松开了。`point` 是松开的位置，被别的窗口打断时为空。返回要不要按平常的右键单击接着处理。
	pub(super) fn finish_band(&mut self, point: Option<Point>, extended: bool) -> Result<bool> {
		if let Some(point) = point {
			self.stretch(point)?;
		}
		let Some(band) = self.end_band()? else {
			return Ok(true);
		};
		let Some(point) = point.filter(|_| band.right && band.shown) else {
			return Ok(true);
		};
		// 和资源管理器一样，松开时弹出框住的图标的菜单。
		let scope = |at: &At| match band.number {
			Some(number) => self.origin(*at) == Some(number) || self.find_tab(number).is_some_and(|(s, f, _)| at.screen == s && at.home == Home::Fence(f)),
			None => at.home == Home::Desktop,
		};
		let first = self.places().into_iter().filter(scope).find(|&at| self.item(at).selected);
		match (first, band.number.and_then(|n| self.find_tab(n))) {
			(Some(at), _) => self.item_menu(at, point, extended, now()),
			(None, Some((screen, fence, _))) => {
				let subject = self.inside(screen, fence);
				self.fence_menu(screen, fence, subject, point, extended, now());
			}
			(None, None) => {}
		}
		Ok(false)
	}

	/// 钩子看到桌面空白处的鼠标，或者桌面在前台时的按键。
	pub(super) fn seen(&mut self, seen: Seen) -> Result<()> {
		match seen {
			Seen::Pressed { right, at, add, twice } => {
				self.leave_field();
				self.stop_drawing()?;
				self.close_menus();
				if let Some(desk) = &mut self.desk {
					// 图标列表藏着，里面的选中状态还在，留着会被快捷键用到。
					desk.send(&Command::ClearSelection);
				}
				self.bring_desktop_forward();
				self.start_band(right, None, at, add);
				if twice && self.desk.as_ref().is_some_and(|d| d.settings.double_click_to_hide) {
					self.toggle_veil();
				}
			}
			Seen::Banding { right } => {
				if let Some(band) = self.band.as_mut().filter(|b| b.right == right && b.number.is_none()) {
					band.shown = true;
				}
				if right && self.banding() {
					self.screens.iter_mut().for_each(|s| s.catch(true));
					self.catching = Some(f64::INFINITY);
				}
			}
			Seen::Released { right, at, alt } => {
				if let Some(band) = self.band.as_ref().filter(|b| b.right == right && b.number.is_none()) {
					let framed = (!right && band.shown).then(|| between(band.from, at));
					self.finish_band(Some(at), false)?;
					if let Some(framed) = framed {
						self.drawn(framed, alt)?;
					}
				}
				if self.catching.is_some() {
					self.catching = Some(now() + CATCH);
				}
			}
			Seen::Outside(at) => self.pressed_outside(at),
			Seen::Key(key, mods) => {
				self.focus = None;
				self.key(key, mods)?;
			}
			// 工具可能刚装好、刚启动，看一下，下次就能接下来。
			Seen::Spared => self.check_tool(),
			Seen::Letter(letter) => {
				self.focus = None;
				self.type_ahead(letter);
			}
		}
		Ok(())
	}

	/// 接住了在桌面上松开的右键。返回真时这一下已经处理过了。
	pub(super) fn caught(&mut self, point: Point) -> Result<bool> {
		if self.catching.is_none() {
			return Ok(false);
		}
		// 钩子那边的消息可能晚到，谁先到谁处理。
		if self.band.as_ref().is_some_and(|b| b.right && b.number.is_none()) {
			self.finish_band(Some(point), false)?;
		}
		self.stop_catching();
		Ok(true)
	}

	fn stop_catching(&mut self) {
		if self.catching.take().is_some() {
			self.screens.iter_mut().for_each(|s| s.catch(false));
		}
	}

	/// 没等到松开的消息也要放手。返回下次要看的时刻。
	pub(super) fn tend_catching(&mut self) -> Option<f64> {
		let until = self.catching?;
		if now() >= until {
			self.stop_catching();
		}
		self.catching.filter(|t| t.is_finite())
	}
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn a_thin_band_still_touches() {
		let icon = Rect::new(10, 10, 20, 20);
		let point = |x, y| Point { x, y };
		assert!(touches(between(point(0, 15), point(40, 15)), icon));
		assert!(touches(between(point(40, 40), point(29, 29)), icon));
		assert!(!touches(between(point(0, 0), point(10, 40)), icon));
		assert!(!touches(between(point(30, 0), point(60, 60)), icon));
	}
}
