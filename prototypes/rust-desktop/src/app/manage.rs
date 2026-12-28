//! 分区本身的变化：移动、调整大小、松手避让、卷起和悬停展开、标题栏按钮的显示。规则与 WPF 版 `FenceWindow.xaml.cs` 一致。

use super::desk::group_of;
use super::studio::tried;
use super::*;
use crate::content::Hint;
use crate::frame::{Shape, Sides, Style};
use crate::placement::{self, Lines, auto_edge, expanded, free_spot, hover_extent, least_size, pull_inside, snap_move, stop_at_neighbors, strip_edge};
use crate::screen::Slide;
use crate::settings::{AppSettings, FenceSettings, FenceView, RollEdge, TabAlignment, parse_color};
use crate::skin::{Skin, Theme};

/// 鼠标离开分区以后，标题栏的按钮再留这么久，然后分几步淡出。
const BUTTONS_STAY: f64 = 0.6;
const BUTTONS_FADE: f64 = 0.2;
const FADE_STEPS: f64 = 10.0;

/// 影响操作手感的设置。演示内容没有配置，用不会干扰测量的一组。
#[derive(Clone, Copy, Debug)]
pub(super) struct Habits {
	pub(super) snap: bool,
	/// 调整大小时吸到整列整行。
	pub(super) grid: bool,
	/// 松手时避开别的分区。
	pub(super) avoid: bool,
	pub(super) expand: bool,
	/// 鼠标移开以后隔多久收起临时展开的分区。
	pub(super) collapse_after: f64,
	/// 鼠标停在标签上这么久就切过去。
	pub(super) switch_after: Option<f64>,
	/// 藏着的分区，鼠标停这么久才露出来。
	pub(super) reveal_after: f64,
}

impl Habits {
	fn new(settings: &AppSettings) -> Self {
		let seconds = |ms: i32| f64::from(ms.max(0)) / 1000.0;
		Self {
			snap: settings.snap_to_edges,
			grid: settings.snap_to_grid,
			avoid: true,
			expand: settings.expand_on_hover,
			collapse_after: seconds(settings.collapse_delay).max(0.1),
			switch_after: settings.switch_tab_on_hover.then(|| seconds(settings.tab_hover_delay)),
			reveal_after: seconds(settings.auto_hide_reveal_delay),
		}
	}

	const DEMO: Self = Self { snap: true, grid: true, avoid: false, expand: false, collapse_after: 0.4, switch_after: None, reveal_after: 0.0 };
}

/// 分区的排布，自己没有设的跟随全局设置。
pub(super) fn style_of(theme: &Theme, settings: &AppSettings, fence: &FenceSettings) -> Style {
	let standard = theme.columns.unwrap_or(Style::default().columns);
	let bare = !theme.revealed && !fence.show_title_bar.unwrap_or(settings.show_title_bars);
	let details = fence.view == FenceView::Details;
	let widths = [fence.details_date_width, fence.details_type_width, fence.details_size_width];
	Style {
		edge: fence.roll_edge,
		bare,
		// 展开时没有标题栏的，收起以后也不露出来。
		hides: bare || !theme.revealed && fence.auto_hide.unwrap_or(settings.auto_hide),
		view: fence.view,
		icon: fence.icon_size.unwrap_or(settings.default_icon_size).dip(),
		names: fence.show_icon_names.unwrap_or(settings.show_icon_names),
		free: fence.free_layout && fence.view == FenceView::Icons,
		columns: std::array::from_fn(|i| widths[i].map_or(standard[i], |w| w as f32)),
		sorted: super::details::column_of(fence.sort_by).filter(|_| details).map(|column| (column, fence.sort_descending)),
		fill: settings.tabs_fill_width,
		right: settings.tab_alignment == TabAlignment::Right,
		filter: fence.is_portal,
		back: false,
	}
}

/// 按设置定一个标签的样子。子文件夹里和筛选时不自由摆放，子文件夹里要不要按条件筛选也看设置。
pub(super) fn fit(theme: &Theme, settings: &AppSettings, fence: &FenceSettings, tab: &mut Tab) {
	let (style, inside) = (style_of(theme, settings, fence), tab.root.is_some());
	tab.mask = privacy::mask(settings, privacy::Area::of(fence), theme.active);
	tab.guard(fence.password_locked);
	tab.style = Style { back: inside, free: style.free && !inside && !tab.filtered(), filter: style.filter && !tab.sealed, ..style };
	tab.skin = Skin::new(settings, fence, &theme.around);
	tab.smart = fence.smart.as_ref().is_some_and(|s| !inside || s.filter_subfolders);
}

/// 藏着的分区画的细线。
pub(super) fn hidden_line(settings: &AppSettings) -> Option<[f32; 4]> {
	settings.auto_hide_show_line.then(|| parse_color(&settings.auto_hide_line_color).unwrap_or([1.0; 4]))
}

impl App {
	pub(super) fn habits(&self) -> Habits {
		self.desk.as_ref().map_or(Habits::DEMO, |d| Habits::new(&d.settings))
	}

	/// 别的分区停下来以后占着的范围。
	pub(super) fn neighbors(&self, screen: usize, fence: usize) -> Vec<Rect> {
		let s = &self.screens[screen];
		s.fences.iter().enumerate().filter(|&(i, _)| i != fence).map(|(_, f)| f.settled(&s.metrics)).collect()
	}

	/// 拖着的分区在鼠标移到 `cursor` 时看得见的范围。
	fn dragged(&self, d: &Dragging, cursor: Point) -> Rect {
		let s = &self.screens[d.screen];
		let f = &s.fences[d.fence];
		if f.locked {
			return d.shown;
		}
		let (m, habits) = (&s.metrics, self.habits());
		let moved = Point { x: cursor.x - d.from.x, y: cursor.y - d.from.y };
		// 自动测试时不吸附，保证每次刷新都有位移。
		let snaps = d.hand.real() && habits.snap;
		let around: Vec<Rect> = s.fences.iter().enumerate().filter(|&(i, f)| i != d.fence && !d.companions.iter().any(|c| c.is(f))).map(|(_, f)| f.visible()).collect();
		let lines = |rect: Rect| if snaps { Lines::collect(rect, s.work, &around, m.gap, m.snap) } else { Lines::default() };
		if !d.sides.any() {
			let rect = d.shown.offset(moved.x, moved.y);
			return snap_move(rect, &lines(rect), m.snap);
		}
		let on = |side: bool, by: i32| if side { by } else { 0 };
		let raw = Rect {
			left: d.shown.left + on(d.sides.left, moved.x),
			top: d.shown.top + on(d.sides.top, moved.y),
			right: d.shown.right + on(d.sides.right, moved.x),
			bottom: d.shown.bottom + on(d.sides.bottom, moved.y),
		};
		let mut lines = lines(raw);
		if habits.grid && d.hand.real() && !f.collapsed {
			// 整列整行的大小换算成拖着的那条边的位置。
			let (widths, heights) = f.frame(m).grid_sizes(&f.flow, (s.work.width(), s.work.height()));
			lines.left.extend(widths.iter().map(|w| raw.right - w));
			lines.right.extend(widths.iter().map(|w| raw.left + w));
			lines.top.extend(heights.iter().map(|h| raw.bottom - h));
			lines.bottom.extend(heights.iter().map(|h| raw.top + h));
		}
		let least = least_size(m);
		// 收起的那一条厚度不变，不按最小的宽高撑开。
		let least = match (f.collapsed, f.frame(m).vertical()) {
			(false, _) => least,
			(true, true) => (0, least.1),
			(true, false) => (least.0, 0),
		};
		let rect = placement::resize(d.shown, d.sides, moved, &lines, m.snap, least);
		// 卷起的只占一条，展开的部分压着旁边的分区也没有关系。
		if f.rolled_up { rect } else { stop_at_neighbors(d.shown, rect, d.sides, &self.neighbors(d.screen, d.fence), m.gap) }
	}

	/// 正拖着的分区跟到鼠标的位置。
	pub(super) fn pull(&mut self, cursor: Point) {
		self.drag.iter_mut().for_each(|d| d.note(cursor));
		let Some(d) = self.drag.as_ref().filter(|d| d.moved) else {
			return;
		};
		let shown = self.dragged(d, cursor);
		let (screen, fence, sides, start) = (d.screen, d.fence, d.sides, d.shown);
		let (bounds, fitted) = (d.bounds, d.fitted);
		let s = &mut self.screens[screen];
		let f = &s.fences[fence];
		if !sides.any() {
			let (dx, dy) = (shown.left - start.left, shown.top - start.top);
			s.place(&self.painter, fence, bounds.offset(dx, dy), fitted.map(|r| r.offset(dx, dy)));
			return;
		}
		if !f.rolled_up {
			s.place(&self.painter, fence, shown, None);
		} else if shown != start {
			// 只有拖过的方向换成新的大小，临时展开时放不下的那一边不能当成用户改的。
			let vertical = f.frame(&s.metrics).vertical();
			let width = if vertical && !(sides.left || sides.right) { bounds.width() } else { shown.width() };
			let height = if !vertical && !(sides.top || sides.bottom) { bounds.height() } else { shown.height() };
			let fitted = (!f.collapsed).then_some(shown);
			s.place(&self.painter, fence, expanded(shown, (width, height), f.style().edge), fitted);
		}
		let hint = self.hint(screen, fence);
		let s = &mut self.screens[screen];
		if std::mem::replace(&mut s.fences[fence].hint, hint) != hint {
			s.mark_content(fence, None);
		}
	}

	/// 调整大小时装得下几列几行。
	fn hint(&self, screen: usize, fence: usize) -> Option<Hint> {
		let s = &self.screens[screen];
		let f = &s.fences[fence];
		let frame = f.frame(&s.metrics);
		let (widths, heights) = frame.grid_sizes(&f.flow, (s.work.width(), s.work.height()));
		if f.collapsed || heights.is_empty() {
			return None;
		}
		// 留一像素的余量，取整不会少算一行。
		let count = |sizes: &[i32], size: i32| (sizes.iter().filter(|&&v| v <= size + 1).count(), sizes.iter().any(|v| (v - size).abs() <= 1));
		let icons = frame.style.view == FenceView::Icons;
		Some(Hint { columns: icons.then(|| count(&widths, frame.size.0)), rows: count(&heights, frame.size.1) })
	}

	/// 分区拖完了：标题栏换到贴着的那一侧，收进工作区，压住别的分区就滑到空位，没有空位就滑回原处。
	pub(super) fn settle_fence(&mut self, d: &Dragging) -> Result<()> {
		let (screen, fence) = (d.screen, d.fence);
		let s = &mut self.screens[screen];
		if s.fences[fence].hint.take().is_some() {
			s.mark_content(fence, None);
		}
		s.fences[fence].roomy = false;
		if d.origin.is_none() && s.fences[fence].visible() == d.shown {
			return Ok(());
		}
		if !d.companions.is_empty() {
			return self.settle_together(d);
		}
		self.turn_title(screen, fence);
		if !self.habits().avoid {
			return Ok(());
		}
		let s = &self.screens[screen];
		let f = &s.fences[fence];
		let now_at = f.settled(&s.metrics);
		let wanted = if d.sides.any() { now_at } else { pull_inside(now_at, s.work) };
		let to = match free_spot(wanted, &self.neighbors(screen, fence), s.work, s.metrics.gap) {
			Some(spot) => f.bounds.offset(spot.left - now_at.left, spot.top - now_at.top),
			None => match d.origin {
				// 从别的显示器拖来，这里放不下，回到原来的显示器。
				Some((home, bounds)) if home != screen => {
					self.hand_over(screen, fence, home, bounds)?;
					return Ok(());
				}
				Some((_, bounds)) => bounds,
				None => d.bounds,
			},
		};
		self.slide(screen, fence, to);
		Ok(())
	}

	/// 分区 `from` 要并进 `to`：位置大小和标题栏方面的设置都换成 `to` 的。
	pub(super) fn join_frames(&mut self, screen: usize, from: usize, to: usize) {
		let fences = &self.screens[screen].fences;
		let ids: Vec<&String> = fences[from].tabs.iter().map(|t| &t.group.id).collect();
		if let Some(desk) = &mut self.desk
			&& let Some(target) = desk.settings.fence(&fences[to].tab().group.id).cloned()
		{
			desk.settings.fences.iter_mut().filter(|f| ids.contains(&&f.id)).for_each(|f| f.copy_frame(&target));
		}
	}

	/// 滑到 `to`。大小不一样时马上换过去，只有位置是滑的。
	pub(super) fn slide(&mut self, screen: usize, fence: usize, to: Rect) {
		let s = &mut self.screens[screen];
		let from = s.fences[fence].bounds;
		if from == to {
			return;
		}
		if (from.width(), from.height()) == (to.width(), to.height()) {
			s.fences[fence].slide = Some(Slide { from, to, start: now() });
		} else {
			s.place(&self.painter, fence, to, None);
			self.turn_title(screen, fence);
		}
	}

	/// 没有指定方向的分区，标题栏跟着位置换到贴着屏幕的那一侧。
	pub(super) fn turn_title(&mut self, screen: usize, fence: usize) {
		let s = &self.screens[screen];
		let f = &s.fences[fence];
		let Some(settings) = self.settings_of(f.tab().number).filter(|s| s.roll_direction.is_none()) else {
			return;
		};
		let (scale, before) = (s.metrics.scale, settings.roll_edge);
		let size = (f.bounds.width(), f.bounds.height());
		let (edge, bounds) = if f.collapsed {
			// 收起的那一条留在松手的位置，展开的范围改按新的一侧推算。
			let strip = f.visible();
			let edge = strip_edge(strip, before, s.work, scale);
			(edge, expanded(strip, size, edge))
		} else {
			(auto_edge(f.bounds, s.work, scale), f.bounds)
		};
		if edge != before {
			self.set_edge(screen, fence, edge, bounds);
		}
	}

	/// 标题栏换到另一侧，同组的标签一起换。
	pub(super) fn set_edge(&mut self, screen: usize, fence: usize, edge: RollEdge, bounds: Rect) {
		let s = &mut self.screens[screen];
		let f = &mut s.fences[fence];
		f.bounds = bounds;
		f.tabs.iter_mut().for_each(|t| t.style.edge = edge);
		let ids: Vec<String> = f.tabs.iter().map(|t| t.group.id.clone()).collect();
		if let Some(desk) = &mut self.desk {
			desk.settings.fences.iter_mut().filter(|f| ids.contains(&f.id)).for_each(|f| f.roll_edge = edge);
			desk.save_soon();
		}
		self.refit(screen, fence);
	}

	/// 样式变了以后，按卷起、展开的状态重新定露出多长，再重新排。
	pub(super) fn refit(&mut self, screen: usize, fence: usize) {
		let s = &mut self.screens[screen];
		let frame = s.fences[fence].frame(&s.metrics);
		let f = &mut s.fences[fence];
		let edge = f.style().edge;
		(f.fitted, f.roll) = (None, None);
		f.extent = if f.collapsed { frame.strip() } else { frame.extent() };
		if f.rolled_up && !f.collapsed {
			let extent = hover_extent(f.bounds, edge, s.work, frame.strip());
			let whole = crate::frame::reveal(f.bounds, edge, extent);
			(f.fitted, f.extent) = (Some(whole).filter(|&w| w != f.bounds), extent);
		}
		s.reflow(&self.painter, fence);
	}

	/// 进出子文件夹、开关筛选以后，一个标签的样子跟着变。
	pub(super) fn restyle_tab(&mut self, number: usize) {
		let Some((screen, fence, tab)) = self.find_tab(number) else {
			return;
		};
		let f = &mut self.screens[screen].fences[fence];
		let t = &mut f.tabs[tab];
		let current = self.desk.as_ref().map(|d| (d.theme, tried(self.trial.as_ref(), &d.settings)));
		match current.as_ref().and_then(|(theme, settings)| Some((theme, settings, settings.fence(&t.group.id)?))) {
			Some((theme, settings, own)) => fit(theme, settings, own, t),
			None => t.style.back = t.root.is_some(),
		}
		if f.active == tab {
			self.refit(screen, fence);
		}
		self.dirty = true;
	}

	/// 配置改过以后，重新核对每个标签的样子、标题、锁定和文件夹，变了的才重画。
	pub(super) fn restyle(&mut self) {
		let refaced = self.renew_theme();
		let Some(desk) = &self.desk else {
			return;
		};
		let (settings, theme) = (tried(self.trial.as_ref(), &desk.settings).into_owned(), desk.theme);
		let (line, name_line) = (hidden_line(&settings), self.painter.fence_line());
		for screen in 0..self.screens.len() {
			let s = &mut self.screens[screen];
			s.metrics = s.metrics.with_gap(settings.snap_gap).with_line(name_line);
			let line_changed = std::mem::replace(&mut s.line, line) != line;
			for fence in 0..self.screens[screen].fences.len() {
				let s = &mut self.screens[screen];
				let scale = s.metrics;
				let f = &mut s.fences[fence];
				let (mut changed, mut watch) = (refaced, Vec::new());
				for (i, tab) in f.tabs.iter_mut().enumerate() {
					let Some(wanted) = settings.fence(&tab.group.id) else {
						continue;
					};
					let group = group_of(wanted);
					let (before, skin) = (tab.style, tab.skin);
					let covers = (tab.mask, tab.guarded, tab.sealed);
					if refaced {
						tab.measured = 0;
					}
					fit(&theme, &settings, wanted, tab);
					let size = |style: Style| Frame { size: (0, 0), style, metrics: scale }.icon();
					let resized = size(tab.style) != size(before);
					if resized {
						// 序号是对着旧边长的那张大图的。
						tab.all_mut().for_each(|item| item.icon = None);
					}
					let moved = group.folder.as_ref() != tab.mapped();
					if moved {
						tab.sift(None);
						tab.group.items.clear();
						(tab.scroll, tab.listed, tab.root) = (0, false, None);
						tab.group.folder = group.folder;
						fit(&theme, &settings, wanted, tab);
					}
					if tab.group.folder.is_some() && (resized || moved || tab.style.view != before.view) {
						watch.push(i);
					}
					changed |= moved || tab.style != before || tab.skin != skin || (tab.mask, tab.guarded, tab.sealed) != covers || group.title != tab.group.title;
					(tab.group.title, tab.group.desktop) = (group.title, group.desktop);
				}
				if let Some(own) = settings.fence(&f.tab().group.id) {
					changed |= own.locked != f.locked;
					f.locked = own.locked;
				}
				if changed {
					self.refit(screen, fence);
				} else if line_changed && f.away() {
					self.refresh(screen, fence, None);
				}
				for tab in watch {
					self.watch_again(screen, fence, tab);
				}
			}
		}
		self.dirty = true;
		self.lay_out();
		self.masked();
		self.update_hover();
	}

	/// 鼠标进了或者离开了分区：按钮的显示，临时展开和收起。
	pub(super) fn change_over(&mut self, found: Option<(usize, usize)>) {
		let before = std::mem::replace(&mut self.over, found);
		if before == found {
			return;
		}
		self.raise_moved(found);
		let (at, habits) = (now(), self.habits());
		if let Some((screen, fence)) = before {
			let f = &mut self.screens[screen].fences[fence];
			(f.fade_at, f.peek_at) = (Some(at + BUTTONS_STAY), None);
			f.bar.toward(0.0, at);
			if f.rolled_up && !f.collapsed {
				f.collapse_at = Some(at + habits.collapse_after);
			}
			self.leave_locks(screen, fence);
		}
		if let Some((screen, fence)) = found {
			let s = &mut self.screens[screen];
			let f = &mut s.fences[fence];
			(f.fade_at, f.collapse_at) = (None, None);
			f.bar.toward(1.0, at);
			// 藏着的不管「悬停展开」开没开都要能呼出来。
			f.peek_at = (f.away() && self.drag.is_none()).then_some(at + habits.reveal_after);
			if std::mem::replace(&mut f.buttons, 1.0) != 1.0 {
				s.mark_bar(fence);
				self.dirty = true;
			}
			let f = &self.screens[screen].fences[fence];
			if f.rolled_up && f.collapsed && f.peek_at.is_none() && habits.expand && self.drag.is_none() {
				self.peek(screen, fence);
			} else if f.rolled_up && !f.collapsed && f.yielded {
				// 让位以后还没收起又移了回来，重新浮起。
				self.screens[screen].fences[fence].yielded = false;
				self.sync_lift(screen, fence);
			}
		}
	}

	/// 分区的编号要变了，先忘掉鼠标停在谁上面。
	pub(super) fn forget_pointer(&mut self) {
		self.change_over(None);
		self.hover = None;
		for s in &mut self.screens {
			for i in 0..s.fences.len() {
				if s.fences[i].hover.take().is_some() {
					s.mark_content(i, None);
				}
			}
			s.loose.set_hover(None);
		}
		self.dirty = true;
	}

	/// 卷起的分区临时展开，朝屏幕里面，不超出工作区。
	fn peek(&mut self, screen: usize, fence: usize) {
		let s = &mut self.screens[screen];
		let frame = s.frame(fence);
		let f = &mut s.fences[fence];
		(f.collapsed, f.yielded, f.collapse_at, f.peek_at) = (false, false, None, None);
		let edge = f.style().edge;
		let whole = crate::frame::reveal(f.bounds, edge, hover_extent(f.bounds, edge, s.work, frame.strip()));
		s.roll(&self.painter, fence, Some(whole), now());
		if let Err(error) = s.lift(&self.gpu, fence) {
			log(format_args!("把分区放到别的程序上面失败：{error}"));
		}
		self.dirty = true;
	}

	/// 收回临时展开的分区。
	fn unpeek(&mut self, screen: usize, fence: usize) {
		let s = &mut self.screens[screen];
		let f = &mut s.fences[fence];
		(f.collapsed, f.collapse_at) = (true, None);
		let fitted = f.fitted;
		s.roll(&self.painter, fence, fitted, now());
		self.clear_selection(screen, fence);
		self.relock_fence(screen, fence);
		self.dirty = true;
	}

	/// 收起以后图标看不见了，不留选中，免得按键作用到看不见的图标上。
	fn clear_selection(&mut self, screen: usize, fence: usize) {
		for index in 0..self.screens[screen].fences[fence].items().len() {
			self.set_selected(At { screen, home: Home::Fence(fence), index }, false);
		}
	}

	/// 卷起，或者固定展开。
	pub(super) fn toggle(&mut self, screen: usize, fence: usize) {
		let s = &mut self.screens[screen];
		let f = &mut s.fences[fence];
		f.rolled_up = !f.rolled_up;
		(f.collapsed, f.collapse_at) = (f.rolled_up, None);
		let (closing, fitted) = (f.rolled_up, f.fitted);
		s.roll(&self.painter, fence, fitted.filter(|_| closing), now());
		if closing {
			self.clear_selection(screen, fence);
			self.relock_fence(screen, fence);
		}
		let raised = self.is_raised(screen, fence);
		let s = &mut self.screens[screen];
		if let Err(error) = (if raised { Ok(()) } else { s.lower(fence) }).and_then(|()| s.bring_to_front(fence)) {
			log(format_args!("把分区提到最上层失败：{error}"));
		}
		self.dirty = true;
		self.keep_layout();
	}

	/// 卷起、展开和滑动走一步。
	pub(super) fn step_fences(&mut self, at: f64) {
		let (mut landed, mut closed) = (Vec::new(), Vec::new());
		for (s, screen) in self.screens.iter_mut().enumerate() {
			for i in 0..screen.fences.len() {
				let fence = &mut screen.fences[i];
				if let Some(roll) = fence.roll {
					let (extent, finished) = roll.length(at);
					if finished {
						fence.roll = None;
					}
					if extent != fence.extent {
						fence.extent = extent;
						screen.mark(i);
					}
					let fence = &mut screen.fences[i];
					if finished && fence.collapsed {
						if fence.fitted.take().is_some() {
							screen.reflow(&self.painter, i);
						}
						if screen.fences[i].lifted {
							closed.push((s, i));
						}
					}
				}
				let fence = &mut screen.fences[i];
				if let Some(slide) = fence.slide {
					let (bounds, finished) = slide.at(at);
					let (dx, dy) = (bounds.left - fence.bounds.left, bounds.top - fence.bounds.top);
					let fitted = fence.fitted.map(|r| r.offset(dx, dy));
					if finished {
						fence.slide = None;
						landed.push((s, i));
					}
					screen.place(&self.painter, i, bounds, fitted);
				}
			}
		}
		for (screen, fence) in closed {
			self.sync_lift(screen, fence);
		}
		if !landed.is_empty() {
			for (screen, fence) in landed {
				// 收进屏幕以后可能正好贴着边。
				self.turn_title(screen, fence);
			}
			self.keep_layout();
			self.update_hover();
		}
	}

	/// 还有按钮没淡出完，是什么时候淡完。
	pub(super) fn fading(&self) -> Option<f64> {
		self.screens.iter().flat_map(|s| &s.fences).filter_map(|f| f.fade_at).reduce(f64::max).map(|t| t + BUTTONS_FADE + 0.05)
	}

	/// 到点的按钮淡出、临时展开的收起、停在标签上的切换。返回下次要看的时刻。
	pub(super) fn tend_fences(&mut self) -> Option<f64> {
		let (at, habits) = (now(), self.habits());
		let mut next: Option<f64> = None;
		let mut later = |t: f64| next = Some(next.map_or(t, |n: f64| n.min(t)));
		let (mut collapse, mut peek) = (Vec::new(), Vec::new());
		for (s, screen) in self.screens.iter_mut().enumerate() {
			for i in 0..screen.fences.len() {
				let f = &mut screen.fences[i];
				// 菜单开着时按钮不淡出。
				if self.popped.is_some() {
					f.fade_at = f.fade_at.map(|t| t.max(at + BUTTONS_STAY));
				}
				if let Some(start) = f.fade_at {
					let step = ((at - start) / BUTTONS_FADE * FADE_STEPS).floor().clamp(-1.0, FADE_STEPS);
					let opacity = if step < 0.0 { 1.0 } else { 1.0 - (step + 1.0).min(FADE_STEPS) / FADE_STEPS } as f32;
					if opacity > 0.0 {
						later(start + (step + 1.0) * BUTTONS_FADE / FADE_STEPS);
					} else {
						f.fade_at = None;
					}
					if opacity != f.buttons {
						f.buttons = opacity;
						screen.mark_bar(i);
						self.dirty = true;
					}
				}
				let f = &screen.fences[i];
				let (opacity, due) = f.bar.at(at);
				if let Some(due) = due {
					later(due);
				}
				if opacity != f.bar_shown {
					let track = screen.frame(i).track(&f.flow);
					screen.fences[i].bar_shown = opacity;
					if let Some(track) = track {
						screen.mark_content(i, Some(&[track]));
						self.dirty = true;
					}
				}
				let f = &mut screen.fences[i];
				match f.peek_at {
					Some(due) if at >= due => peek.push((s, i)),
					Some(due) => later(due),
					None => {}
				}
				match f.collapse_at {
					Some(due) if at >= due => collapse.push((s, i)),
					Some(due) => later(due),
					None => {}
				}
			}
		}
		for (screen, fence) in peek {
			self.peek(screen, fence);
		}
		for (screen, fence) in collapse {
			// 正拖着、菜单开着、拖着文件经过、预览着它的文件时保持展开，过一会儿再看。
			let busy = self.still_over(screen, fence)
				|| self.previewing(screen, fence)
				|| self.drag.as_ref().is_some_and(|d| (d.screen, d.fence) == (screen, fence))
				|| self.popped.is_some()
				|| self.field.is_some()
				|| self.target.is_some_and(|t| (t.screen, t.fence) == (screen, fence));
			if busy {
				let due = at + habits.collapse_after;
				self.screens[screen].fences[fence].collapse_at = Some(due);
				later(due);
			} else {
				self.unpeek(screen, fence);
			}
		}
		if let (Some(delay), Some(Under::Part(screen, fence, Spot::Tab(tab))), None, None) = (habits.switch_after, self.hover, &self.drag, &self.tab_drag)
			&& self.screens[screen].fences[fence].active != tab
		{
			let due = self.hover_since + delay;
			if at >= due {
				self.switch_tab(screen, fence, tab);
				self.keep_layout();
			} else {
				later(due);
			}
		}
		next
	}

	/// 鼠标在这一点时用哪种光标。
	pub(super) fn cursor_at(shapes: &[Shape], hit: Hit) -> PCWSTR {
		match hit {
			Hit::Edge(fence, sides) if !shapes[fence].locked => match sides {
				Sides { left: true, top: true, .. } | Sides { right: true, bottom: true, .. } => IDC_SIZENWSE,
				Sides { right: true, top: true, .. } | Sides { left: true, bottom: true, .. } => IDC_SIZENESW,
				Sides { left: true, .. } | Sides { right: true, .. } => IDC_SIZEWE,
				_ => IDC_SIZENS,
			},
			_ => IDC_ARROW,
		}
	}
}
