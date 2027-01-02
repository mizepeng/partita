//! 鼠标：悬停、选中、拖动、滚动、菜单和双击。

use super::operations::holds_disk;
use super::*;
use super::together::Companion;
use crate::align::Snap;
use crate::jobs::Menu;
use crate::menu::Subject;
use crate::placement::detached;

/// 鼠标进了分区、停在图标上这么久，就提前准备右键菜单。快速划过的不算。
pub(super) const DWELL: f64 = 0.05;

/// 弹出一个菜单以后过这么久，再准备下一个，不和它抢着出现。
pub(super) const AFTER_SHOW: f64 = 0.3;

/// 准备好的菜单这么久没有用到就不要了，从鼠标最后一次在分区里移动算起。
pub(super) const UNUSED: f64 = 30.0;

/// 鼠标不在分区里时收不到它的消息，隔这么久看一眼有没有靠近。
pub(super) const GLANCE: f64 = 0.1;

pub(super) struct Dragging {
	pub(super) screen: usize,
	pub(super) fence: usize,
	/// 按下时看得见的范围、展开的范围，和临时展开时另外排的范围。
	pub(super) shown: Rect,
	pub(super) bounds: Rect,
	pub(super) fitted: Option<Rect>,
	/// 鼠标真的挪开过。没有挪开只是点了一下，不能吸附到旁边去。
	pub(super) moved: bool,
	/// 拖着哪几条边调整大小，都没有就是移动。
	pub(super) sides: Sides,
	pub(super) from: Point,
	/// 按下的是第几个标签，没有拖动时就切到它。
	pub(super) tab: usize,
	/// 松手会合并到哪个分区。
	pub(super) merge: Option<usize>,
	/// 刚从标签组里拆出来：原来那组里剩下的一个标签的编号。
	pub(super) torn: Option<usize>,
	/// 拖到过别的显示器：原来在第几个显示器，展开的范围是什么。
	pub(super) origin: Option<(usize, Rect)>,
	pub(super) hand: Hand,
	/// 框选以后跟着一起移动的分区。
	pub(super) companions: Vec<Companion>,
	/// 上一次吸在哪里。
	pub(super) snap: std::cell::Cell<Snap>,
}

impl Dragging {
	/// 鼠标到了 `cursor`，记下有没有真的挪开。
	pub(super) fn note(&mut self, cursor: Point) {
		let (width, height) = unsafe { (GetSystemMetrics(SM_CXDRAG), GetSystemMetrics(SM_CYDRAG)) };
		self.moved |= !self.hand.real() || (cursor.x - self.from.x).abs() >= width || (cursor.y - self.from.y).abs() >= height;
	}
}

/// 按住 Shift 拖着一个标签，还没有离开标题栏。
pub(super) struct TabDrag {
	pub(super) screen: usize,
	pub(super) fence: usize,
	pub(super) tab: usize,
	pub(super) hand: Hand,
}

/// 鼠标的位置从哪里来。自动测试时按轨迹移动，不读真实鼠标。
#[derive(Clone, Copy)]
pub(super) enum Hand {
	Real,
	/// 从 `from` 开始绕圈。
	Circle { start: f64, from: Point, radius: f64 },
	/// 用 `seconds` 秒匀速走到 `to`，然后停住。
	Line { start: f64, from: Point, to: Point, seconds: f64 },
}

/// 不在任何屏幕里。
pub(super) const FAR: Point = Point { x: -1_000_000, y: -1_000_000 };

thread_local! {
	/// 自动测试时真手的位置，跟着最近一条模拟的鼠标消息。空的就读真实鼠标。
	pub(super) static HELD: std::cell::Cell<Option<Point>> = const { std::cell::Cell::new(None) };
	/// 自动测试时也照看真手有没有靠近分区。平时隔离桌面上不看，要查靠近的才打开，先放好 `HELD`。
	pub(super) static WATCHED: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

impl Hand {
	pub(super) const fn real(&self) -> bool {
		matches!(self, Self::Real)
	}

	pub(super) fn at(&self, time: f64) -> Point {
		match *self {
			Self::Real => {
				if let Some(point) = HELD.get() {
					return point;
				}
				let mut point = POINT::default();
				let _ = unsafe { GetCursorPos(&mut point) };
				Point { x: point.x, y: point.y }
			}
			Self::Circle { start, from, radius } => {
				let moved = circle(time - start, radius, SCRIPT_SPEED);
				Point { x: from.x + moved.x, y: from.y + moved.y }
			}
			Self::Line { start, from, to, seconds } => {
				let part = ((time - start) / seconds).clamp(0.0, 1.0);
				let along = |a: i32, b: i32| a + (f64::from(b - a) * part).round() as i32;
				Point { x: along(from.x, to.x), y: along(from.y, to.y) }
			}
		}
	}
}

/// 在图标上按下了左键，还没有松开。
pub(super) struct Press {
	pub(super) window: HWND,
	pub(super) from: Point,
	pub(super) target: At,
	/// 按下的是已经选中的图标。可能是要拖走全部选中的，松开时没有拖才只选它一个。
	pub(super) deferred: bool,
	/// 没有按着 Ctrl 或 Shift。
	pub(super) plain: bool,
}

impl App {
	/// 看不看真手靠近了没有。隔离桌面上鼠标不在那里，不看。
	pub(super) fn watches_hand(&self) -> bool {
		!self.isolated || WATCHED.get()
	}

	/// 真实鼠标在分区上或附近时，每一帧都读最新的位置。
	pub(super) fn follow(&mut self, at: f64) {
		if !self.watches_hand() || (self.pointer.is_none() && self.cursor.is_none()) {
			return;
		}
		let cursor = Some(Hand::Real.at(at)).filter(|&p| self.pointer.is_some() || self.nearby(p));
		if cursor != self.cursor {
			self.cursor = cursor;
			self.lively = at + LINGER;
		}
	}

	/// 鼠标不在分区里时，隔一会儿看它有没有靠近、挪动或者走远。
	///
	/// 主循环一直等着 `glance_at`，到点就要往后推。已经靠近了也一样，停在过去会让主循环不停空转。
	pub(super) fn glance(&mut self) {
		let at = now();
		if !self.watches_hand() || self.pointer.is_some() || at < self.glance_at {
			return;
		}
		self.glance_at = at + GLANCE;
		let cursor = Some(Hand::Real.at(at)).filter(|&p| self.nearby(p));
		if cursor != self.cursor {
			self.cursor = cursor;
			self.lively = at + LINGER;
		}
	}

	/// 这个位置近得能让哪个分区先亮起来，并且露着的是桌面，不是盖在上面的窗口。
	pub(super) fn nearby(&self, point: Point) -> bool {
		!self.veil.fences && self.screens.iter().any(|s| s.visible().iter().any(|&r| approach(r, point, s.metrics.scale) > 0.0)) && over_desktop(point)
	}

	/// 按住 Shift 拖着标签：在标题栏里就换顺序，离开得够远就拆出来，接着当普通分区拖。
	pub(super) fn drag_tab(&mut self, at: f64) -> Result<()> {
		let Some(t) = &mut self.tab_drag else {
			return Ok(());
		};
		let cursor = t.hand.at(at);
		let s = &mut self.screens[t.screen];
		let frame = s.frame(t.fence);
		let f = &mut s.fences[t.fence];
		let whole = f.whole();
		if frame.bar().offset(whole.left, whole.top).inflate(s.metrics.title).contains(cursor) {
			let to = frame.tab_at(&f.strips, Point { x: cursor.x - whole.left, y: cursor.y - whole.top });
			if to != t.tab {
				f.move_tab(t.tab, to);
				t.tab = to;
				s.reflow(&self.painter, t.fence);
				self.dirty = true;
			}
			return Ok(());
		}
		let (screen, from, tab, hand) = (t.screen, t.fence, t.tab, t.hand);
		self.tab_drag = None;
		self.forget_pointer();
		let s = &mut self.screens[screen];
		let f = &s.fences[from];
		let bounds = detached(s.work, (f.bounds.width(), f.bounds.height()), f.style().edge, frame.strip(), cursor);
		let fence = s.detach(&self.gpu, &self.painter, from, tab, bounds)?;
		s.fences[fence].motion.birth(at);
		let torn = Some(s.fences[from].tab().number);
		let f = &s.fences[fence];
		self.drag = Some(Dragging { screen, fence, shown: f.visible(), bounds, fitted: None, sides: Sides::default(), from: cursor, tab: 0, merge: None, torn, origin: None, moved: false, hand, companions: Vec::new(), snap: Default::default() });
		self.dirty = true;
		Ok(())
	}

	/// 拖着分区时，和要合并进去的那个、或者刚拆出来的那一组之间拉着液桥。
	pub(super) fn connect(&mut self, at: f64) -> Result<()> {
		let Some(d) = &self.drag else {
			return Ok(());
		};
		let torn = d.torn.and_then(|number| self.find_tab(number)).filter(|t| t.0 == d.screen).map(|t| t.1);
		let s = &mut self.screens[d.screen];
		match d.merge.or(torn) {
			Some(to) => s.link(&self.gpu, d.fence, s.fences[to].visible(), at),
			None => {
				s.unlink(at);
				Ok(())
			}
		}
	}

	/// 拖着分区时，看松手会不会合并，换掉标题栏上的提示。
	pub(super) fn aim(&mut self, cursor: Point) {
		let Some(d) = &mut self.drag else {
			return;
		};
		// 绕圈的自动拖动只看画面，不合并。几个分区一起移动时也不合并。
		if !d.companions.is_empty() || matches!(d.hand, Hand::Circle { .. }) || d.sides.any() || self.screens[d.screen].fences[d.fence].locked {
			return;
		}
		let s = &self.screens[d.screen];
		let found = merge_target(&s.order, &s.shapes(), cursor, d.fence);
		let before = std::mem::replace(&mut d.merge, found);
		if found == before {
			return;
		}
		let screen = d.screen;
		for (fence, highlight) in [(before, None), (found, Some(Highlight::Merge))] {
			if let Some(fence) = fence {
				self.hint_merge(screen, fence, highlight);
			}
		}
	}

	/// 换掉一个标题栏上的提示。
	pub(super) fn hint_merge(&mut self, screen: usize, fence: usize, highlight: Option<Highlight>) {
		let s = &mut self.screens[screen];
		s.fences[fence].highlight = highlight;
		s.mark_content(fence, None);
		self.dirty = true;
	}

	/// 换到第几个标签，新旧内容在同一次提交里换掉。
	pub(super) fn switch_tab(&mut self, screen: usize, fence: usize, tab: usize) {
		if self.screens[screen].fences[fence].active == tab {
			return;
		}
		// 输入框在换下去的标题上。
		self.leave_field();
		let f = &self.screens[screen].fences[fence];
		if self.focus == Some(f.tab().number) {
			self.focus = Some(f.tabs[tab].number);
		}
		let s = &mut self.screens[screen];
		// 正滑到一半时从当时的位置和材质接着变。
		let f = &s.fences[fence];
		let (capsule, before) = (f.look.capsule, f.shown_material());
		s.activate(&self.painter, fence, tab);
		let f = &mut s.fences[fence];
		let previous = before.filter(|&b| f.skin().glass() && b != f.skin().material);
		f.motion.slide(capsule, previous, now());
		self.dirty = true;
		self.update_hover();
	}

	/// 按鼠标当前的位置更新悬停的图标，只重画换掉的和新的两格。
	pub(super) fn update_hover(&mut self) {
		let gripped = self.grip.as_ref().and_then(|g| self.find_tab(g.number)).map(|(screen, fence, _)| (screen, fence));
		let held = self.drag.as_ref().map(|d| (d.screen, d.fence)).or_else(|| self.tab_drag.as_ref().map(|t| (t.screen, t.fence))).or(gripped);
		let hit = self.pointer.and_then(|(window, point)| self.hit(window, point));
		// 从分区里拖出选框时鼠标归它，经过别的分区不算进去。
		let banded = self.band.as_ref().filter(|b| b.shown()).and_then(Band::number).and_then(|n| self.find_tab(n)).map(|(screen, fence, _)| (screen, fence));
		self.change_over(held.or(banded).or_else(|| hit.and_then(|(screen, hit)| Some((screen, hit.fence()?)))));
		if held.is_none() {
			self.bare_title(hit.and_then(|(screen, hit)| if let Hit::Title(fence) | Hit::Button(fence, _) = hit { Some((screen, fence)) } else { None }));
		}
		if let Some((screen, hit)) = hit.filter(|_| held.is_none()) {
			let cursor = match self.pointer.and_then(|(window, point)| self.under(window, point)) {
				Some(Under::Part(_, _, Spot::Crumb(_) | Spot::Lock(_))) => IDC_HAND,
				None if self.pointer.is_some_and(|(window, point)| self.cover_under(window, point).is_some()) => IDC_HAND,
				None if self.pointer.is_some_and(|(_, point)| matches!(hit, Hit::Title(fence) if self.filter_under(screen, fence, point))) => IDC_IBEAM,
				Some(Under::Part(_, _, Spot::Divider(_))) => IDC_SIZEWE,
				_ => Self::cursor_at(&self.screens[screen].shapes(), hit),
			};
			show_cursor(cursor, self.isolated);
		}
		let idle = held.is_none() && !self.banding();
		let found = self.pointer.filter(|_| idle).and_then(|(window, point)| self.under(window, point));
		let before = self.hover;
		if found == before {
			return;
		}
		self.hover = found;
		(self.hover_since, self.prepared) = (now(), false);
		for (under, on) in [(before, false), (found, true)] {
			let Some(under) = under else {
				continue;
			};
			let (screen, fence, spot) = match under {
				Under::Part(screen, fence, spot) => (screen, fence, spot),
				Under::Item(At { screen, home: Home::Fence(fence), index }) => (screen, fence, Spot::Item(index)),
				Under::Item(At { screen, home: Home::Desktop, index }) => {
					self.screens[screen].loose.set_hover(on.then_some(index));
					self.dirty = true;
					continue;
				}
			};
			self.screens[screen].fences[fence].hover = on.then_some(spot);
			let area = match spot {
				Spot::Tab(_) | Spot::Lock(_) | Spot::Crumb(_) | Spot::Button(_) => self.screens[screen].frame(fence).bar(),
				Spot::Column(_) | Spot::Divider(_) | Spot::Thumb => self.part_area(screen, fence, spot),
				Spot::Item(index) => self.cell(screen, fence, index),
			};
			self.refresh(screen, fence, Some(&[area]));
		}
	}

	/// 这个位置上的标签或图标。没有合并的分区，标题不算标签。
	pub(super) fn under(&self, window: HWND, point: Point) -> Option<Under> {
		match self.hit(window, point)? {
			(screen, Hit::Title(fence)) if let Some(tab) = self.lock_under(screen, fence, point) => Some(Under::Part(screen, fence, Spot::Lock(tab))),
			(screen, Hit::Title(fence)) => {
				let crumb = || self.crumb_under(screen, fence, point).map(|index| Under::Part(screen, fence, Spot::Crumb(index)));
				self.tab_under(screen, fence, point).map(|tab| Under::Part(screen, fence, Spot::Tab(tab))).or_else(crumb)
			}
			(screen, Hit::Button(fence, button)) => Some(Under::Part(screen, fence, Spot::Button(button))),
			(screen, Hit::Body(fence)) if let Some(spot) = self.part_under(screen, fence, point) => Some(Under::Part(screen, fence, spot)),
			_ => self.item_under(window, point).map(Under::Item),
		}
	}

	/// 标题栏上这个位置是第几个标签，没有合并时为空。
	pub(super) fn tab_under(&self, screen: usize, fence: usize, point: Point) -> Option<usize> {
		let s = &self.screens[screen];
		let f = &s.fences[fence];
		(f.tabs.len() > 1).then(|| s.frame(fence).tab_at(&f.strips, f.shape(&s.metrics).local(point)))
	}

	/// 标题栏上这个位置是路径里能点的第几段。
	pub(super) fn crumb_under(&self, screen: usize, fence: usize, point: Point) -> Option<usize> {
		let s = &self.screens[screen];
		let f = &s.fences[fence];
		let local = f.shape(&s.metrics).local(point);
		f.crumbs.iter().position(|c| c.pressable() && c.area.contains(local)).filter(|_| f.tab().typed.is_none())
	}

	/// 这个位置在还在筛选的框上，点了接着改。正在改的那个另有窗口。
	fn filter_under(&self, screen: usize, fence: usize, point: Point) -> bool {
		let s = &self.screens[screen];
		let (f, frame) = (&s.fences[fence], s.frame(fence));
		f.tab().typed.is_some() && f.tabs.len() == 1 && frame.field(self.painter.lead(&frame, f.tab(), f.locked, f.tabs.len())).contains(f.shape(&s.metrics).local(point))
	}

	/// 这个位置上的图标，分区里的和散放的都算。
	pub(super) fn item_under(&self, window: HWND, point: Point) -> Option<At> {
		let (screen, hit) = self.hit(window, point)?;
		let s = &self.screens[screen];
		match hit {
			Hit::Desktop => s.loose.at(point).map(|index| At { screen, home: Home::Desktop, index }),
			Hit::Body(fence) => {
				let f = &s.fences[fence];
				let (frame, local) = (s.frame(fence), f.shape(&s.metrics).local(point));
				let open = f.open.filter(|&(i, lines)| frame.view().contains(local) && frame.open_face(frame.cell(&f.flow, f.tab().scroll, i), lines).contains(local)).map(|o| o.0);
				open.or_else(|| frame.item_at(&f.flow, f.tab().scroll, local)).map(|index| At { screen, home: Home::Fence(fence), index })
			}
			Hit::Title(_) | Hit::Button(..) | Hit::Edge(..) => None,
		}
	}

	/// 看得见的全部图标，散放的在前。
	pub(super) fn places(&self) -> Vec<At> {
		let loose = |(screen, s): (usize, &Screen)| (0..s.loose.icons().len()).map(move |index| At { screen, home: Home::Desktop, index }).collect::<Vec<_>>();
		let fenced = |(screen, s): (usize, &Screen)| {
			s.fences.iter().enumerate().flat_map(move |(f, fence)| (0..fence.items().len()).map(move |index| At { screen, home: Home::Fence(f), index })).collect::<Vec<_>>()
		};
		let screens = || self.screens.iter().enumerate();
		screens().flat_map(loose).chain(screens().flat_map(fenced)).collect()
	}

	pub(super) fn item(&self, at: At) -> &Item {
		let s = &self.screens[at.screen];
		match at.home {
			Home::Desktop => &s.loose.icons()[at.index].item,
			Home::Fence(fence) => &s.fences[fence].items()[at.index],
		}
	}

	pub(super) fn set_selected(&mut self, at: At, selected: bool) {
		self.turns += 1;
		let (s, turn) = (&mut self.screens[at.screen], self.turns);
		match at.home {
			Home::Desktop => self.dirty |= s.loose.select(at.index, selected, turn),
			Home::Fence(fence) => {
				let item = &mut s.fences[fence].tab_mut().group.items[at.index];
				if item.selected != selected {
					(item.selected, item.turn) = (selected, turn);
					let cell = self.cell(at.screen, fence, at.index);
					self.refresh(at.screen, fence, Some(&[cell]));
				}
			}
		}
	}

	/// 图标都不选中，框选中的分区不变。
	pub(super) fn deselect(&mut self) {
		for at in self.places() {
			self.set_selected(at, false);
		}
	}

	/// 选中一个图标，其余取消。`add` 为真时只切换这一个。`None` 是全部取消。整个桌面共用一组选中。
	pub(super) fn select(&mut self, target: Option<At>, add: bool) {
		if !add {
			self.clear_chosen();
		}
		for at in self.places() {
			let hit = target == Some(at);
			if add && !hit {
				continue;
			}
			let selected = if add { !self.item(at).selected } else { hit };
			self.set_selected(at, selected);
		}
	}

	/// 一个图标归谁管：映射分区的编号，桌面上的（散放的和桌面分区里的）是空的。
	pub(super) fn origin(&self, at: At) -> Option<usize> {
		match at.home {
			Home::Desktop => None,
			Home::Fence(fence) => {
				let tab = self.screens[at.screen].fences[fence].tab();
				(!tab.group.desktop).then_some(tab.number)
			}
		}
	}

	/// 从 `at` 发起的菜单或拖动带上哪些选中的图标。
	///
	/// 桌面上的可以跨分区合在一起，映射分区的只和同一个分区的合在一起。合不到一起的取消选中，看到什么就是什么。
	pub(super) fn gather(&mut self, at: At) -> Vec<PathBuf> {
		let origin = self.origin(at);
		let selected: Vec<At> = self.places().into_iter().filter(|&a| self.item(a).selected).collect();
		let mut paths = Vec::new();
		for a in selected {
			if self.origin(a) == origin {
				paths.extend(self.item(a).path.clone());
			} else {
				self.set_selected(a, false);
			}
		}
		paths
	}

	/// 滚动 `delta`，正数往上，一格滚轮是 120。
	pub(super) fn wheel(&mut self, window: HWND, point: Point, delta: i32) {
		let Some((screen, hit)) = self.hit(window, point) else {
			return;
		};
		if let Hit::Title(fence) = hit {
			// 标签条上滚轮换标签，到头不循环。
			let f = &self.screens[screen].fences[fence];
			let to = if delta > 0 { f.active.saturating_sub(1) } else { (f.active + 1).min(f.tabs.len() - 1) };
			if to != f.active {
				self.switch_tab(screen, fence, to);
				self.keep_layout();
			}
			return;
		}
		let Hit::Body(fence) = hit else {
			return;
		};
		// 改名的输入框不跟着内容滚。
		if self.field.as_ref().is_some_and(|f| matches!(f.purpose, edit::Purpose::Name(_))) {
			self.leave_field();
		}
		let s = &self.screens[screen];
		let step = s.frame(fence).wheel_step(&s.fences[fence].flow);
		self.scroll_by(screen, fence, -delta * step / WHEEL_DELTA as i32);
	}

	/// 按着图标移动得够远，就开始拖出文件。
	pub(super) fn start_drag_out(&mut self, point: Point) {
		let Some(press) = &self.press else {
			return;
		};
		let (dx, dy) = unsafe { (GetSystemMetrics(SM_CXDRAG), GetSystemMetrics(SM_CYDRAG)) };
		if (point.x - press.from.x).abs() <= dx && (point.y - press.from.y).abs() <= dy {
			return;
		}
		self.name_click = None;
		let (window, target, from) = (press.window, press.target, press.from);
		self.press = None;
		let paths = self.gather(target);
		if !paths.is_empty() {
			self.begin_drag_out(target, &paths, from);
			// 接下来鼠标归系统的拖放管，收不到移动和离开。
			self.pointer = None;
			self.update_hover();
			let preview = self.preview(target, paths.len(), point).inspect_err(|error| log(format_args!("画不出拖动的预览图：{error}"))).ok();
			self.next = Some(Next::DragOut(window, paths, preview));
		}
	}

	/// 右键点这个图标时，菜单是关于哪些文件的。只是鼠标停在上面，还不能取消别处的选中。
	pub(super) fn subject_of(&self, at: At) -> Subject {
		let item = self.item(at);
		let origin = self.origin(at);
		let paths: Vec<PathBuf> = if item.selected {
			self.places().into_iter().filter(|&a| self.item(a).selected && self.origin(a) == origin).filter_map(|a| self.item(a).path.clone()).collect()
		} else {
			item.path.clone().into_iter().collect()
		};
		// 磁盘图标没有系统的菜单。
		if paths.is_empty() || holds_disk(&paths) { Subject::Own } else { Subject::Items(paths) }
	}

	/// 没有准备好的菜单进程就启动一个，再让它先加载 `subject` 的菜单。
	pub(super) fn prepare_menu(&mut self, subject: Subject, urgent: bool) {
		let Some(watcher) = &self.watcher else {
			return;
		};
		self.prepare_at = None;
		self.prepared = subject != Subject::Own;
		let menu = self.ready_menu.get_or_insert_with(|| Menu::start(watcher.reporter.clone()));
		// 只弹本程序自己的条目时不用加载什么，练手反而要它多等半秒。
		if !(urgent && subject == Subject::Own) {
			menu.load(subject, urgent);
		}
	}

	/// 鼠标进了分区就启动菜单进程，停在哪个图标上就先加载哪个的，太久没用就不要了。返回下次要看的时刻。
	pub(super) fn tend_menu(&mut self) -> Option<f64> {
		let at = now();
		let target = self.hovered_item();
		if self.ready_menu.is_none() {
			let start = self.prepare_at?;
			if at < start {
				return Some(start);
			}
			// 正好停在图标上，就直接加载它的。
			let subject = target.filter(|_| at >= self.hover_since + DWELL).map_or(Subject::Own, |t| self.subject_of(t));
			self.prepare_menu(subject, false);
		}
		let unused = self.moved + UNUSED;
		if at >= unused {
			self.ready_menu = None;
			return None;
		}
		let Some(target) = target.filter(|_| !self.prepared) else {
			return Some(unused);
		};
		if at < self.hover_since + DWELL {
			return Some(self.hover_since + DWELL);
		}
		let subject = self.subject_of(target);
		// 演示内容没有文件，也不用再看。
		self.prepare_menu(subject, false);
		self.prepared = true;
		Some(unused)
	}

	/// 鼠标停在哪个图标上，停在标签上不算。
	pub(super) fn hovered_item(&self) -> Option<At> {
		match self.hover? {
			Under::Item(at) => Some(at),
			Under::Part(..) => None,
		}
	}

	pub(super) fn double_click(&mut self, window: HWND, point: Point) -> Result<()> {
		// 第一下可能正好点在名称上，双击是要打开。
		self.name_click = None;
		match self.hit(window, point) {
			Some((screen, Hit::Title(fence))) if self.crumb_under(screen, fence, point).is_none() && self.lock_under(screen, fence, point).is_none() => {
				self.toggle(screen, fence);
				return Ok(());
			}
			// 连着点按钮，第二下也算一次。
			Some((_, Hit::Button(..) | Hit::Edge(..) | Hit::Title(_))) => return self.press(window, point, MODIFIERKEYS_FLAGS(0)),
			Some((screen, Hit::Body(fence))) if self.reset_widths(screen, fence, point) => return Ok(()),
			// 在表头和滚动条上连着点，每一下都算。
			Some((screen, Hit::Body(fence))) if self.press_part(window, screen, fence, point) => return Ok(()),
			_ => {}
		}
		let Some(at) = self.item_under(window, point) else {
			return self.press(window, point, MODIFIERKEYS_FLAGS(0));
		};
		// 单击就打开时，第一下松开时已经打开过。
		if self.opens_at_once(at) {
			return Ok(());
		}
		let all = if self.item(at).selected { self.chosen_items() } else { vec![at] };
		self.open_all(&all)
	}

	pub(super) fn handle_events(&mut self) -> Result<()> {
		while let Some(event) = EVENTS.with_borrow_mut(VecDeque::pop_front) {
			if let Event::Down(..) | Event::ContextDown(..) | Event::Context(..) | Event::DoubleClick(..) | Event::Key(_) = event {
				self.hush();
			}
			match event {
				Event::Move(window, point) => {
					MOVE_PENDING.store(false, Ordering::Release);
					// 隔离桌面上鼠标其实不在窗口里，登记以后会马上收到离开。
					if !self.isolated {
						let mut track = TRACKMOUSEEVENT { cbSize: size_of::<TRACKMOUSEEVENT>() as u32, dwFlags: TME_LEAVE, hwndTrack: window, dwHoverTime: 0 };
						let _ = unsafe { TrackMouseEvent(&mut track) };
					}
					// 拖放的时候收不到移动，收到了说明早就结束了，只是离开的那一声来时正忙着，没有处理。标着的也要去掉。
					if !self.dragging_out && self.entered.is_some() {
						self.carry_over(None);
						self.aim_at(None)?;
						self.highlight(None)?;
					}
					self.pointer = Some((window, point));
					self.cursor = Some(point);
					self.moves += 1;
					self.moved = now();
					// 鼠标消息一秒可能有上千条，留给下一帧一起画。
					self.lively = self.moved + LINGER;
					if self.watcher.is_some() && self.ready_menu.is_none() {
						self.prepare_at.get_or_insert(self.moved + DWELL);
					}
					self.try_band(point);
					self.update_hover();
					self.start_drag_out(point);
				}
				// 分区搬到了另一个窗口里，原来那个窗口的离开可以晚到。
				Event::Leave(window) if self.pointer.is_some_and(|p| p.0 != window) => {}
				Event::Leave(_) => {
					self.pointer = None;
					self.lively = now() + LINGER;
					// 真实鼠标可能还在附近，由每一帧去看。
					if !self.watches_hand() {
						self.cursor = None;
					}
					self.moves += 1;
					if self.menus == 0 {
						self.prepare_at = None;
					}
					self.update_hover();
				}
				Event::Down(window, point, keys) => self.press(window, point, keys)?,
				Event::Wheel(window, point, delta) => self.wheel(window, point, delta),
				Event::Up(point) => self.release(Some(point))?,
				Event::ContextDown(window, point) => {
					let subject = self.subject_at(window, point);
					if subject != Subject::Own {
						self.moved = now();
						self.prepare_menu(subject, true);
					}
					self.press_right(window, point);
				}
				Event::Context(window, point, extended) => {
					if !self.caught(point)? && (self.band.is_none() || self.finish_band(Some(point), extended)?) {
						self.context_menu(window, point, extended);
					}
				}
				Event::DoubleClick(window, point) => self.double_click(window, point)?,
				Event::Lost => self.release(None)?,
				Event::Key(code) => self.key_down(code)?,
				Event::Field(edit, typed) => self.typed(edit, typed)?,
				Event::Back(window, point) => {
					if let Some(number) = self.hit(window, point).and_then(|(s, hit)| Some(self.screens[s].fences[hit.fence()?].tab().number)) {
						self.navigate_up(number);
					}
				}
				Event::Displays => self.displays_changed(),
				Event::Wallpaper => self.wallpaper_changed(),
				Event::Ambience => self.ambience_changed(),
				Event::Clipboard => self.clipboard_changed(),
				Event::Order(order) => self.task(crate::single::Task::Order(order))?,
				Event::Task(task) => self.task(task)?,
				Event::TrayMenu(point) => self.tray_menu(point),
				Event::NoticeClicked => self.notice_clicked()?,
				Event::Hotkey(id) => self.hotkey(id),
				Event::PeekOver => self.end_peek(true),
				Event::Interrupted => {
					self.pause_aloft();
					self.end_peek(false);
					self.close_preview(false);
				}
				Event::Searched(told) => self.searched(told),
				Event::Taskbar => {
					if let Some(tray) = &mut self.tray {
						tray.add();
					}
				}
				Event::Quit => self.quit = true,
				Event::Asked(window, ask) => {
					self.obey(window, &ask)?;
					ask.finish();
				}
			}
		}
		// 动画期间留给下一帧一起提交，每次刷新只提交一次。
		if !self.animating() {
			self.commit()?;
		}
		Ok(())
	}

	pub(super) fn hit(&self, window: HWND, point: Point) -> Option<(usize, Hit)> {
		let index = self.screens.iter().position(|s| s.owns(window))?;
		Some((index, self.screens[index].hit(point)))
	}

	pub(super) fn press(&mut self, window: HWND, point: Point, keys: MODIFIERKEYS_FLAGS) -> Result<()> {
		// 筛选框没写东西时，离开它就会收起，要先看它是不是开着。
		let filtering = self.hit(window, point).and_then(|(s, hit)| self.screens[s].fences[hit.fence()?].tab().typed.as_ref()).is_some();
		(self.name_click, self.knock) = (None, None);
		self.leave_field();
		self.close_menus();
		self.pressed_outside(point);
		let Some((screen, hit)) = self.hit(window, point) else {
			return Ok(());
		};
		let Some(fence) = hit.fence() else {
			self.press_item(window, point, keys);
			return Ok(());
		};
		self.focus = Some(self.screens[screen].fences[fence].tab().number);
		self.raise_on_click(screen, fence);
		let s = &mut self.screens[screen];
		s.bring_to_front(fence)?;
		let local = s.local(fence, point);
		s.fences[fence].motion.press(local, now(), s.metrics.scale);
		if let Hit::Title(_) = hit
			&& let Some(tab) = self.lock_under(screen, fence, point)
		{
			self.press_lock(screen, fence, tab);
			return Ok(());
		}
		// 按住 Alt 在哪里都能拖动分区，没有标题栏的分区靠它。
		let hit = if matches!(hit, Hit::Body(_)) && self.alt_down() && !self.screens[screen].fences[fence].locked { Hit::Title(fence) } else { hit };
		match hit {
			Hit::Title(_) | Hit::Edge(..) => {
				let hand = match self.script.take() {
					Some(Hand::Circle { radius, .. }) => Hand::Circle { start: now(), from: point, radius },
					Some(Hand::Line { to, seconds, .. }) => Hand::Line { start: now(), from: point, to, seconds },
					Some(Hand::Real) | None => Hand::Real,
				};
				if hand.real() {
					unsafe { SetCapture(window) };
				}
				let sides = if let Hit::Edge(_, sides) = hit { sides } else { Sides::default() };
				let tab = if sides.any() { None } else { self.tab_under(screen, fence, point) };
				let companions = if sides.any() { Vec::new() } else { self.companions(screen, fence) };
				let f = &mut self.screens[screen].fences[fence];
				if let Some(tab) = tab.filter(|_| keys.contains(MK_SHIFT) && !f.locked) {
					self.tab_drag = Some(TabDrag { screen, fence, tab, hand });
				} else {
					// 滑动的途中又按住，就停在这里。
					f.slide = None;
					f.roomy = sides.any();
					self.drag = Some(Dragging { screen, fence, shown: f.visible(), bounds: f.bounds, fitted: f.fitted, sides, from: point, tab: tab.unwrap_or(f.active), merge: None, torn: None, origin: None, moved: false, hand, companions, snap: Default::default() });
				}
				self.update_hover();
			}
			Hit::Button(_, Button::Roll) => self.toggle(screen, fence),
			Hit::Button(_, Button::Menu) => self.button_menu(screen, fence),
			Hit::Button(_, Button::Filter) => {
				let number = self.screens[screen].fences[fence].tab().number;
				self.toggle_filter(number, filtering)?;
			}
			Hit::Button(_, Button::Back) => {
				let number = self.screens[screen].fences[fence].tab().number;
				self.navigate_up(number);
			}
			// 松开的时候还在上面才验证。
			Hit::Body(_) if let Some(number) = self.cover_under(window, point) => self.knock = Some((window, number)),
			Hit::Body(fence) if self.press_part(window, screen, fence, point) => {}
			Hit::Body(_) => self.press_item(window, point, keys),
			Hit::Desktop => {}
		}
		Ok(())
	}

	/// 在图标上或者图标之间的空白处按下。按住 Ctrl 切换这一个，按住 Shift 选中从当前项到它的一段。
	fn press_item(&mut self, window: HWND, point: Point, keys: MODIFIERKEYS_FLAGS) {
		let (control, shift) = (keys.contains(MK_CONTROL), keys.contains(MK_SHIFT));
		// 捕获鼠标，拖出分区以后也收得到移动。
		if !self.isolated {
			unsafe { SetCapture(window) };
		}
		let Some(target) = self.item_under(window, point) else {
			let number = self.hit(window, point).and_then(|(s, hit)| Some(self.screens[s].fences[hit.fence()?].tab().number));
			return self.start_band(false, number, point, control || shift);
		};
		self.focus = self.zone(target);
		let deferred = self.item(target).selected && !control && !shift;
		self.press = Some(Press { window, from: point, target, deferred, plain: !control && !shift });
		if deferred && !self.opens_at_once(target) {
			self.press_name(target, point);
		}
		if shift {
			self.select_range(target);
		} else if !deferred {
			self.select(Some(target), control);
		}
		self.lead = self.item(target).path.clone();
		if !shift {
			self.anchor.clone_from(&self.lead);
		}
	}

	/// 按下右键。分区的空白处按着挪开也是框选，图标上的等松开再弹菜单。
	fn press_right(&mut self, window: HWND, point: Point) {
		self.name_click = None;
		self.leave_field();
		self.close_menus();
		self.pressed_outside(point);
		if let Some((screen, fence)) = self.hit(window, point).and_then(|(screen, hit)| Some((screen, hit.fence()?))) {
			self.raise_on_click(screen, fence);
		}
		if let Some((screen, Hit::Body(fence))) = self.hit(window, point)
			&& self.item_under(window, point).is_none()
			&& self.part_under(screen, fence, point).is_none()
			&& self.cover_under(window, point).is_none()
		{
			if !self.isolated {
				unsafe { SetCapture(window) };
			}
			let number = self.screens[screen].fences[fence].tab().number;
			self.start_band(true, Some(number), point, false);
		}
	}

	/// 这个图标上的按键归哪个标签管，散放的归桌面。
	pub(super) fn zone(&self, at: At) -> Option<usize> {
		match at.home {
			Home::Desktop => None,
			Home::Fence(fence) => Some(self.screens[at.screen].fences[fence].tab().number),
		}
	}

	/// 设置里让单击就打开。
	fn opens_at_once(&self, at: At) -> bool {
		self.desk.as_ref().is_some_and(|d| if at.home == Home::Desktop { d.settings.desktop_single_click_open } else { d.settings.fence_single_click_open })
	}

	/// 结束拖动。松开时按松开的位置落定，而不是当时的鼠标位置。
	pub(super) fn release(&mut self, point: Option<Point>) -> Result<()> {
		if self.band.as_ref().is_some_and(Band::left) {
			self.finish_band(point, false)?;
		}
		if let Some((window, number)) = self.knock.take()
			&& point.is_some_and(|p| self.cover_under(window, p) == Some(number))
		{
			self.unlock(number);
		}
		// 按着的时候被别的窗口打断。松开以后也会来一次，那时已经在算时间了。
		self.name_click.take_if(|c| point.is_none() && !c.released());
		if let Some(press) = self.press.take()
			&& let Some(point) = point
		{
			let _ = unsafe { ReleaseCapture() };
			if press.deferred {
				self.select(Some(press.target), false);
			}
			self.release_name(self.item_under(press.window, point));
			if press.plain && self.opens_at_once(press.target) && self.item_under(press.window, point) == Some(press.target) {
				self.open(press.target)?;
			}
		}
		self.let_go(point)?;
		if self.tab_drag.take_if(|t| t.hand.real()).is_some() {
			let _ = unsafe { ReleaseCapture() };
		}
		// 松手的位置可能还没有哪一帧画过。
		if let Some(point) = point {
			self.cross(point)?;
			self.pull(point);
			self.pull_along()?;
			self.aim(point);
		}
		self.tab_drag = None;
		let Some(d) = self.drag.take() else {
			return Ok(());
		};
		self.hide_guides();
		self.screens[d.screen].unlink(now());
		if d.hand.real() {
			let _ = unsafe { ReleaseCapture() };
		}
		let still = d.origin.is_none() && self.screens[d.screen].fences[d.fence].visible() == d.shown;
		// 被别的窗口打断时留在当前的位置，也不合并。
		if let Some(to) = d.merge.filter(|_| point.is_some() && !still) {
			self.forget_pointer();
			self.join_frames(d.screen, d.fence, to);
			let screen = &mut self.screens[d.screen];
			screen.fences[to].highlight = None;
			let to = screen.merge(&self.gpu, &self.painter, d.fence, to)?;
			self.dirty = true;
			let names: Vec<&str> = self.screens[d.screen].fences[to].tabs.iter().map(|t| t.group.title.as_str()).collect();
			log(format_args!("合并成标签页：{}", names.join("、")));
			self.update_hover();
			self.keep_layout();
			return Ok(());
		}
		if let Some(to) = d.merge {
			self.hint_merge(d.screen, to, None);
		}
		self.settle_fence(&d)?;
		if still && point.is_some() && !d.sides.any() {
			self.switch_tab(d.screen, d.fence, d.tab);
			let f = &self.screens[d.screen].fences[d.fence];
			let to = self.crumb_under(d.screen, d.fence, d.from).and_then(|i| f.crumbs[i].to.clone());
			if to.is_some() {
				self.navigate(f.tab().number, to);
			} else if self.filter_under(d.screen, d.fence, d.from) {
				let number = f.tab().number;
				self.open_filter(number)?;
			}
		}
		self.update_hover();
		self.keep_layout();
		Ok(())
	}

	/// 按住了 Alt。
	fn alt_down(&self) -> bool {
		self.mods().alt
	}
}

/// 换掉鼠标的光标。隔离桌面上不换。
fn show_cursor(cursor: PCWSTR, isolated: bool) {
	if CURSOR.replace(cursor) == cursor || isolated {
		return;
	}
	if let Ok(cursor) = unsafe { LoadCursorW(None, cursor) } {
		unsafe { SetCursor(Some(cursor)) };
	}
}
