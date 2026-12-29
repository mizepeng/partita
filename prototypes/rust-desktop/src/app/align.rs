//! 拖动分区时怎么吸附、画哪些提示线，和框选以后一次排好几个分区。规则与 WPF 版 `FenceWindow.Alignment.cs`、`FenceManager.Alignment.cs` 一致。

use windows::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_CONTROL};

use super::command::{Command, Offer, open, when};
use super::*;
use crate::align::{self, Arrange, Drag, Guide, Neighbor, Options, Refusal, Snap};
use crate::entries::Entry;
use crate::frame::reveal;
use crate::placement::{auto_edge, expanded, least_size, pull_inside};

impl App {
	/// 按着 Ctrl 时不吸附。别的程序在前台时也要看得出来。
	fn unsnapped(&self) -> bool {
		if self.isolated { self.held.control } else { unsafe { GetAsyncKeyState(i32::from(VK_CONTROL.0)) < 0 } }
	}

	/// 四个角都在某个显示器的工作区里。跨在两个显示器上的也算。
	fn reachable(&self, rect: Rect) -> bool {
		let corners = [(rect.left, rect.top), (rect.right - 1, rect.top), (rect.left, rect.bottom - 1), (rect.right - 1, rect.bottom - 1)];
		corners.into_iter().all(|(x, y)| self.screens.iter().any(|s| s.work.contains(Point { x, y })))
	}

	/// 拖着的分区在鼠标移到 `cursor` 时看得见的范围，和要画的提示线。
	pub(super) fn dragged(&self, d: &Dragging, cursor: Point, snap: &mut Snap) -> (Rect, Vec<Guide>) {
		let s = &self.screens[d.screen];
		let f = &s.fences[d.fence];
		if f.locked {
			return (d.shown, Vec::new());
		}
		let (m, habits) = (&s.metrics, self.habits());
		let moved = Point { x: cursor.x - d.from.x, y: cursor.y - d.from.y };
		// 收起的那一条厚度不变，不按最小的宽高撑开。
		let least = match (f.collapsed, f.frame(m).vertical()) {
			(false, _) => least_size(m),
			(true, true) => (0, least_size(m).1),
			(true, false) => (least_size(m).0, 0),
		};
		// 自动测试时不吸附，保证每次刷新都有位移。
		let paused = !d.hand.real() || self.unsnapped() || d.merge.is_some();
		let options = Options {
			work: s.work,
			scale: f64::from(m.scale),
			gap: if paused && d.hand.real() { 0.0 } else { habits.gap },
			margin: habits.margin,
			edges: habits.snap && !paused,
			align: habits.align,
			grid: habits.grid && !paused && !f.collapsed,
		};
		let mut raw = align::proposed(d.shown, d.sides, moved, least);
		// 拖出边界的，先收到松手时本来就会去的地方。
		if options.edges && !s.work.encloses(raw) {
			if d.sides.any() {
				if s.area.contains(cursor) {
					raw = align::limit_sizing(raw, d.sides, s.work, least);
				}
			} else if d.companions.is_empty() && !f.rolled_up && !self.reachable(raw) {
				raw = pull_inside(raw, s.work);
			}
		}
		let neighbors = self.around(d);
		// 整列整行的大小。
		let (widths, heights) = if options.grid && d.sides.any() { f.frame(m).grid_sizes(&f.flow, (s.work.width(), s.work.height())) } else { Default::default() };
		let drag = Drag { start: d.shown, raw, sides: d.sides, least, grid: (&widths, &heights), rolled: f.rolled_up };
		let (rect, mut guides) = snap.resolve(&drag, &options, &neighbors, |rect| self.others_fit(d, rect, &neighbors));
		if f.rolled_up && !guides.is_empty() {
			// 卷起的松手时只看收起的那一条，会被挪开的就不画线。
			let strip = self.strip_after(d, rect);
			if neighbors.iter().any(|n| n.bounds.intersect(strip).is_some()) || (!d.sides.any() && !self.reachable(strip)) {
				snap.clear();
				guides.clear();
			}
		}
		if !habits.align {
			guides.clear();
		}
		(rect, guides)
	}

	/// 不能压住的分区，跟着一起移动的不算。次序不随层级变。
	fn around(&self, d: &Dragging) -> Vec<Neighbor> {
		let mut found = Vec::new();
		for (screen, s) in self.screens.iter().enumerate() {
			let others = s.fences.iter().enumerate().filter(|&(i, f)| (screen, i) != (d.screen, d.fence) && !d.companions.iter().any(|c| c.is(f)));
			found.extend(others.map(|(_, f)| Neighbor { bounds: f.settled(&s.metrics), visible: !f.away() }));
		}
		found.sort_by_key(|n| (n.bounds.left, n.bounds.top, n.bounds.right, n.bounds.bottom));
		found
	}

	/// 拖着的分区吸到 `rect` 时，一起移动的别的分区是不是都放得下。
	fn others_fit(&self, d: &Dragging, rect: Rect, neighbors: &[Neighbor]) -> bool {
		let from = d.origin.map_or(d.bounds, |o| o.1);
		let (dx, dy) = (d.bounds.left - from.left + rect.left - d.shown.left, d.bounds.top - from.top + rect.top - d.shown.top);
		let monitors = self.monitors();
		d.companions.iter().all(|c| {
			let place = c.settled.offset(dx, dy);
			let work = crate::placement::monitor_of(&monitors, place).map(|i| monitors[i].work);
			work.is_some_and(|w| w.encloses(place)) && !neighbors.iter().any(|n| n.bounds.intersect(place).is_some())
		})
	}

	/// 卷起的分区拖到看得见的范围是 `shown` 时松手，收起的那一条在哪里。
	fn strip_after(&self, d: &Dragging, shown: Rect) -> Rect {
		let s = &self.screens[d.screen];
		let f = &s.fences[d.fence];
		if f.collapsed {
			return shown;
		}
		let whole = expanded(shown, resized(d, shown, f.frame(&s.metrics).vertical()), f.style().edge);
		let automatic = self.settings_of(f.tab().number).is_some_and(|own| own.roll_direction.is_none());
		let edge = if automatic { auto_edge(whole, s.work, s.metrics.scale) } else { f.style().edge };
		reveal(whole, edge, f.frame(&s.metrics).strip())
	}

	/// 收起提示线。
	pub(super) fn hide_guides(&mut self) {
		for screen in &mut self.screens {
			self.dirty |= screen.hide_guides();
		}
	}

	/// 这个标签所在的分区和别的分区一起框选中了。
	pub(super) fn is_chosen(&self, number: usize) -> bool {
		let chosen = self.arrangeable();
		chosen.len() >= 2 && chosen.contains(&number)
	}

	/// 框选了两个以上、这个分区也在里面时，菜单里排在最前面的「对齐与分布」。
	pub(super) fn arrange_entry(&self, offer: &mut Offer, screen: usize, fence: usize) -> Option<Entry> {
		if !self.is_chosen(self.screens[screen].fences[fence].tab().number) {
			return None;
		}
		let chosen = self.arrangeable();
		let mut entries = Vec::new();
		for (i, how) in Arrange::ALL.into_iter().enumerate() {
			if i > 0 && i % 3 == 0 {
				entries.push(Entry::default());
			}
			entries.push(when(chosen.len() >= how.least(), offer.item(text::arrange::name(how), Command::Arrange(chosen.clone(), how))));
		}
		Some(open(text::arrange::menu(), entries))
	}

	/// 框选的、看得见的分区，按标签的编号。
	fn arrangeable(&self) -> Vec<usize> {
		if self.veil.fences {
			return Vec::new();
		}
		let mut found: Vec<usize> = self.screens.iter().flat_map(|s| &s.fences).filter(|f| f.chosen && !f.away()).map(|f| f.tab().number).collect();
		// 次序不随层级和所在的显示器变。
		found.sort_unstable();
		found
	}

	/// 把框选的分区排好，有一个放不了就都不动，说明原因。
	pub(super) fn arrange(&mut self, chosen: &[usize], how: Arrange) -> Result<()> {
		let refuse = |app: &mut Self, why| app.tell(text::arrange::menu(), text::arrange::refusal(why).to_owned());
		// 菜单开着的时候分区可能变了，或者还在滑动。
		let places: Vec<(usize, usize)> = chosen.iter().filter_map(|&number| self.find_tab(number)).map(|(screen, fence, _)| (screen, fence)).collect();
		if self.arrangeable() != chosen || self.drag.is_some() || places.iter().any(|&(s, f)| self.screens[s].fences[f].slide.is_some()) {
			return refuse(self, Refusal::Selection);
		}
		let settled = |s: &Screen, f: usize| s.fences[f].settled(&s.metrics);
		let zones: Vec<(Rect, bool)> = places.iter().map(|&(s, f)| (settled(&self.screens[s], f), self.screens[s].fences[f].locked)).collect();
		let monitors = self.monitors();
		let Some(home) = zones.first().and_then(|z| crate::placement::monitor_of(&monitors, z.0)) else {
			return Ok(());
		};
		let everything = self.screens.iter().enumerate().flat_map(|(i, s)| (0..s.fences.len()).map(move |f| (i, f)));
		let obstacles: Vec<Rect> = everything.filter(|at| !places.contains(at)).map(|(s, f)| settled(&self.screens[s], f)).collect();
		let targets = match align::arrange(how, &zones, monitors[home].work, &obstacles) {
			Ok(targets) => targets,
			Err(why) => return refuse(self, why),
		};
		for ((&(screen, fence), (from, _)), to) in places.iter().zip(&zones).zip(targets) {
			let (dx, dy) = (to.left - from.left, to.top - from.top);
			if (dx, dy) == (0, 0) {
				continue;
			}
			let s = &mut self.screens[screen];
			let f = &s.fences[fence];
			let (bounds, fitted) = (f.bounds.offset(dx, dy), f.fitted.map(|r| r.offset(dx, dy)));
			s.place(&self.painter, fence, bounds, fitted);
			// 卷起的保持原来的方向，那一条要停在排好的地方。
			if !self.screens[screen].fences[fence].rolled_up {
				self.turn_title(screen, fence);
			}
		}
		log(format_args!("排好了 {} 个分区：{how:?}", places.len()));
		self.dirty = true;
		self.update_hover();
		self.keep_layout();
		Ok(())
	}
}

/// 卷起的分区拖到看得见的范围是 `shown` 时，展开的宽高。只有拖过的方向换成新的大小，临时展开时放不下的那一边不能当成用户改的。
pub(super) fn resized(d: &Dragging, shown: Rect, vertical: bool) -> (i32, i32) {
	let width = if vertical && !(d.sides.left || d.sides.right) { d.bounds.width() } else { shown.width() };
	let height = if !vertical && !(d.sides.top || d.sides.bottom) { d.bounds.height() } else { shown.height() };
	(width, height)
}
