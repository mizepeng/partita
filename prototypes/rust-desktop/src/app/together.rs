//! 框选分区、几个分区一起移动，和拖到一半按 Esc 放弃。规则与 WPF 版 `FenceManager`、`FenceWindow` 一致。

use super::*;
use crate::placement::{band_reach, free_offset, nearest_display};
use crate::screen::Fence;

/// 跟着一起移动的分区，和拖动前的位置。
pub(super) struct Companion {
	/// 其中一个标签的编号。
	number: usize,
	screen: usize,
	bounds: Rect,
	fitted: Option<Rect>,
	/// 收起以后占着的范围，展开着就是整个。
	pub(super) settled: Rect,
}

impl Companion {
	pub(super) fn is(&self, fence: &Fence) -> bool {
		fence.tabs.iter().any(|t| t.number == self.number)
	}
}

impl App {
	/// 选中这些分区，边框标成蓝色。原来选中的取消。
	fn choose_fences(&mut self, chosen: &[(usize, usize)]) {
		for (screen, s) in self.screens.iter_mut().enumerate() {
			for fence in 0..s.fences.len() {
				let on = chosen.contains(&(screen, fence));
				if std::mem::replace(&mut s.fences[fence].chosen, on) != on {
					s.mark_content(fence, None);
					self.dirty = true;
				}
			}
		}
	}

	/// 点了桌面空白处、点了图标、拖了没有选中的分区，都会取消。
	pub(super) fn clear_chosen(&mut self) {
		self.choose_fences(&[]);
	}

	/// 选框框住了整个分区就选中，卷起的按收起的那一条算。返回有没有框住。
	pub(super) fn choose_in(&mut self, band: Rect) -> bool {
		let near = |x, y| nearest_display(self.screens.iter().map(|s| s.area), Point { x, y }).map(|i| &self.screens[i]);
		// 左、上两边看左上角在哪个显示器，右、下两边看右下角的。
		let (Some(start), Some(end)) = (near(band.left, band.top), near(band.right, band.bottom)) else {
			return false;
		};
		let (first, last) = (band_reach(band, start.work, start.metrics.scale), band_reach(band, end.work, end.metrics.scale));
		let reach = Rect { left: first.left, top: first.top, right: last.right, bottom: last.bottom };
		let inside = |(screen, s): (usize, &Screen)| {
			let found = s.fences.iter().enumerate().filter(|(_, f)| reach.encloses(f.settled(&s.metrics)));
			found.map(|(fence, _)| (screen, fence)).collect::<Vec<_>>()
		};
		let found: Vec<(usize, usize)> = self.screens.iter().enumerate().flat_map(inside).collect();
		if found.is_empty() {
			return false;
		}
		self.choose_fences(&found);
		log(format_args!("框选了 {} 个分区", found.len()));
		true
	}

	/// 拖动这个分区时跟着一起移动的：它是选中的分区之一时，其余选中的、没锁定的。
	pub(super) fn companions(&mut self, screen: usize, fence: usize) -> Vec<Companion> {
		if !self.screens[screen].fences[fence].chosen {
			self.clear_chosen();
			return Vec::new();
		}
		let mut found = Vec::new();
		for (s, on) in self.screens.iter_mut().enumerate() {
			let metrics = on.metrics;
			for (_, f) in on.fences.iter_mut().enumerate().filter(|(i, f)| (s, *i) != (screen, fence) && f.chosen && !f.locked) {
				// 正滑向空位的停在这里，免得两边抢着摆。
				f.slide = None;
				found.push(Companion { number: f.tab().number, screen: s, bounds: f.bounds, fitted: f.fitted, settled: f.settled(&metrics) });
			}
		}
		found
	}

	/// 其余分区跟着挪同样的距离。按拖动前的位置算，不累积误差。
	pub(super) fn pull_along(&mut self) -> Result<()> {
		let Some(d) = self.drag.as_ref().filter(|d| d.moved && !d.companions.is_empty()) else {
			return Ok(());
		};
		let (from, to) = (d.origin.map_or(d.bounds, |o| o.1), self.screens[d.screen].fences[d.fence].bounds);
		let (dx, dy) = (to.left - from.left, to.top - from.top);
		let moves: Vec<_> = d.companions.iter().map(|c| (c.number, c.screen, c.bounds.offset(dx, dy), c.fitted.map(|r| r.offset(dx, dy)))).collect();
		for (number, home, bounds, fitted) in moves {
			let Some((screen, fence, _)) = self.find_tab(number) else {
				continue;
			};
			let shared = |s: &Screen| s.area.intersect(bounds).map_or(0, |r| i64::from(r.width()) * i64::from(r.height()));
			// 一样多时留在原处。
			let on = (0..self.screens.len()).max_by_key(|&i| (shared(&self.screens[i]), i == screen)).unwrap_or(screen);
			let ratio = self.screens[on].metrics.scale / self.screens[home].metrics.scale;
			let scaled = |v: i32| (v as f32 * ratio).round() as i32;
			let bounds = Rect::new(bounds.left, bounds.top, scaled(bounds.width()), scaled(bounds.height()));
			if on == screen {
				self.screens[screen].place(&self.painter, fence, bounds, fitted.filter(|_| on == home));
			} else {
				self.hand_over(screen, fence, on, bounds)?;
			}
		}
		Ok(())
	}

	/// 一起移动的分区拖完了：保持相对位置，整组滑到最近的空位。放不下就全都滑回原处。
	pub(super) fn settle_together(&mut self, d: &Dragging) -> Result<()> {
		let leader = &self.screens[d.screen].fences[d.fence];
		let home = d.origin.unwrap_or((d.screen, d.bounds));
		let all: Vec<_> = std::iter::once((leader.tab().number, home)).chain(d.companions.iter().map(|c| (c.number, (c.screen, c.bounds)))).collect();
		let places: Vec<(usize, usize)> = all.iter().filter_map(|&(number, _)| self.find_tab(number)).map(|(screen, fence, _)| (screen, fence)).collect();
		let settled = |&(screen, fence): &(usize, usize)| self.screens[screen].fences[fence].settled(&self.screens[screen].metrics);
		let everything = self.screens.iter().enumerate().flat_map(|(s, on)| (0..on.fences.len()).map(move |f| (s, f)));
		let others: Vec<Rect> = everything.filter(|at| !places.contains(at)).map(|at| settled(&at)).collect();
		let moving: Vec<Rect> = places.iter().map(settled).collect();
		let works: Vec<Rect> = places.iter().map(|p| self.screens[p.0].work).collect();
		let offset = if self.habits().avoid { free_offset(&moving, &works, &others, self.screens[d.screen].metrics.gap) } else { Some(Point { x: 0, y: 0 }) };
		match offset {
			Some(Point { x: 0, y: 0 }) => places.into_iter().for_each(|(screen, fence)| self.turn_title(screen, fence)),
			Some(by) => {
				for (screen, fence) in places {
					let to = self.screens[screen].fences[fence].bounds.offset(by.x, by.y);
					self.slide(screen, fence, to);
				}
			}
			None => {
				for (number, (home, bounds)) in all {
					match self.find_tab(number) {
						Some((screen, fence, _)) if screen == home => self.slide(screen, fence, bounds),
						Some((screen, fence, _)) => {
							self.hand_over(screen, fence, home, bounds)?;
						}
						None => {}
					}
				}
			}
		}
		Ok(())
	}

	/// 拖到一半按了 Esc，全都回到拖动前的样子。返回是不是正拖着。
	pub(super) fn cancel_drag(&mut self) -> Result<bool> {
		let Some(d) = self.drag.take() else {
			return Ok(false);
		};
		if d.hand.real() {
			let _ = unsafe { ReleaseCapture() };
		}
		self.hide_guides();
		self.screens[d.screen].unlink(now());
		if let Some(to) = d.merge {
			self.hint_merge(d.screen, to, None);
		}
		let f = &mut self.screens[d.screen].fences[d.fence];
		(f.hint, f.roomy) = (None, false);
		let (home, bounds) = d.origin.unwrap_or((d.screen, d.bounds));
		let leader = Companion { number: f.tab().number, screen: home, bounds, fitted: d.fitted.filter(|_| d.origin.is_none()), settled: bounds };
		for c in std::iter::once(leader).chain(d.companions) {
			let Some((screen, fence, _)) = self.find_tab(c.number) else {
				continue;
			};
			let fence = if screen == c.screen {
				self.screens[screen].place(&self.painter, fence, c.bounds, c.fitted);
				self.screens[screen].mark_content(fence, None);
				fence
			} else {
				self.hand_over(screen, fence, c.screen, c.bounds)?
			};
			let f = &self.screens[c.screen].fences[fence];
			if f.rolled_up && !f.collapsed && c.fitted.is_none() {
				self.refit(c.screen, fence);
			}
		}
		self.dirty = true;
		self.update_hover();
		self.keep_layout();
		Ok(true)
	}
}
