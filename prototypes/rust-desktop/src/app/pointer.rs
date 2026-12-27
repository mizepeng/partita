//! 鼠标：悬停、选中、拖动、滚动、菜单和双击。

use super::*;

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
	pub(super) origin: Rect,
	pub(super) from: Point,
	/// 按下的是第几个标签，没有拖动时就切到它。
	pub(super) tab: usize,
	/// 松手会合并到哪个分区。
	pub(super) merge: Option<usize>,
	pub(super) hand: Hand,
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

impl Hand {
	pub(super) const fn real(&self) -> bool {
		matches!(self, Self::Real)
	}

	pub(super) fn at(&self, time: f64) -> Point {
		match *self {
			Self::Real => {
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
}

impl App {
	/// 真实鼠标在分区上或附近时，每一帧都读最新的位置。
	pub(super) fn follow(&mut self, at: f64) {
		if self.isolated || (self.pointer.is_none() && self.cursor.is_none()) {
			return;
		}
		let cursor = Some(Hand::Real.at(at)).filter(|&p| self.pointer.is_some() || self.nearby(p));
		if cursor != self.cursor {
			self.cursor = cursor;
			self.lively = at + LINGER;
		}
	}

	/// 鼠标不在分区里时，隔一会儿看它有没有靠近。
	pub(super) fn glance(&mut self) {
		let at = now();
		if self.isolated || self.pointer.is_some() || self.cursor.is_some() || at < self.glance_at {
			return;
		}
		self.glance_at = at + GLANCE;
		let point = Hand::Real.at(at);
		if self.nearby(point) {
			self.cursor = Some(point);
			self.lively = at + LINGER;
		}
	}

	/// 这个位置近得能让哪个分区先亮起来，并且露着的是桌面，不是盖在上面的窗口。
	pub(super) fn nearby(&self, point: Point) -> bool {
		self.screens.iter().any(|s| s.visible().iter().any(|&r| approach(r, point, s.metrics.scale) > 0.0)) && over_desktop(point)
	}

	/// 按住 Shift 拖着标签：在标题栏里就换顺序，离开得够远就拆出来，接着当普通分区拖。
	pub(super) fn drag_tab(&mut self, at: f64) -> Result<()> {
		let Some(t) = &mut self.tab_drag else {
			return Ok(());
		};
		let cursor = t.hand.at(at);
		let s = &mut self.screens[t.screen];
		let f = &mut s.fences[t.fence];
		let title = s.metrics.title;
		if f.bounds.with_height(title).inflate(title).contains(cursor) {
			let to = s.metrics.tab_at(f.bounds.width(), f.tabs.len(), cursor.x - f.bounds.left);
			if to != t.tab {
				f.move_tab(t.tab, to);
				t.tab = to;
				let (screen, fence) = (t.screen, t.fence);
				let area = Rect::new(0, 0, f.bounds.width(), title);
				self.refresh(screen, fence, Some(&[area]));
			}
			return Ok(());
		}
		let origin = detached(s.work, f.size(), title, cursor);
		let fence = s.detach(&self.gpu, t.fence, t.tab, origin)?;
		self.drag = Some(Dragging { screen: t.screen, fence, origin, from: cursor, tab: 0, merge: None, hand: t.hand });
		self.tab_drag = None;
		self.dirty = true;
		Ok(())
	}

	/// 拖着分区时，看松手会不会合并，换掉标题栏上的提示。
	pub(super) fn aim(&mut self, cursor: Point) {
		let Some(d) = &mut self.drag else {
			return;
		};
		// 绕圈的自动拖动只看画面，不合并。
		if matches!(d.hand, Hand::Circle { .. }) {
			return;
		}
		let s = &self.screens[d.screen];
		let found = merge_target(&s.order, &s.visible(), &s.metrics, cursor, d.fence);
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
		let area = Rect::new(0, 0, s.fences[fence].bounds.width(), s.metrics.title);
		self.refresh(screen, fence, Some(&[area]));
	}

	/// 换到第几个标签，新旧内容在同一次提交里换掉。
	pub(super) fn switch_tab(&mut self, screen: usize, fence: usize, tab: usize) {
		let f = &mut self.screens[screen].fences[fence];
		if f.active == tab {
			return;
		}
		f.activate(tab);
		// 正滑到一半时从当时的位置接着滑。
		f.motion.slide(f.look.capsule, now());
		self.refresh(screen, fence, None);
		self.update_hover();
	}

	/// 按鼠标当前的位置更新悬停的图标，只重画换掉的和新的两格。
	pub(super) fn update_hover(&mut self) {
		let idle = self.drag.is_none() && self.tab_drag.is_none();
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
				Under::Tab(screen, fence, index) => (screen, fence, Spot::Tab(index)),
				Under::Item(At { screen, home: Home::Fence(fence), index }) => (screen, fence, Spot::Item(index)),
				Under::Item(At { screen, home: Home::Desktop, index }) => {
					self.screens[screen].loose.set_hover(on.then_some(index));
					self.dirty = true;
					continue;
				}
			};
			let s = &mut self.screens[screen];
			let f = &mut s.fences[fence];
			f.hover = on.then_some(spot);
			let area = match spot {
				Spot::Tab(index) => s.metrics.tab(f.bounds.width(), f.tabs.len(), index),
				Spot::Item(index) => self.cell(screen, fence, index),
			};
			self.refresh(screen, fence, Some(&[area]));
		}
	}

	/// 这个位置上的标签或图标。没有合并的分区，标题不算标签。
	pub(super) fn under(&self, window: HWND, point: Point) -> Option<Under> {
		if let (screen, Hit::Title(fence)) = self.hit(window, point)? {
			return self.tab_under(screen, fence, point).map(|tab| Under::Tab(screen, fence, tab));
		}
		self.item_under(window, point).map(Under::Item)
	}

	/// 标题栏上这个位置是第几个标签，没有合并时为空。
	pub(super) fn tab_under(&self, screen: usize, fence: usize, point: Point) -> Option<usize> {
		let s = &self.screens[screen];
		let f = &s.fences[fence];
		(f.tabs.len() > 1).then(|| s.metrics.tab_at(f.bounds.width(), f.tabs.len(), point.x - f.bounds.left))
	}

	/// 这个位置上的图标，分区里的和散放的都算。
	pub(super) fn item_under(&self, window: HWND, point: Point) -> Option<At> {
		let (screen, hit) = self.hit(window, point)?;
		let s = &self.screens[screen];
		match hit {
			Hit::Desktop => s.loose.at(point).map(|index| At { screen, home: Home::Desktop, index }),
			Hit::Body(fence) => {
				let f = &s.fences[fence];
				let local = Point { x: point.x - f.bounds.left, y: point.y - f.bounds.top };
				s.metrics.item_at(f.size(), f.items().len(), f.tab().scroll, local).map(|index| At { screen, home: Home::Fence(fence), index })
			}
			Hit::Title(_) | Hit::Chevron(_) => None,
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
		let s = &mut self.screens[at.screen];
		match at.home {
			Home::Desktop => self.dirty |= s.loose.select(at.index, selected),
			Home::Fence(fence) => {
				let item = &mut s.fences[fence].tab_mut().group.items[at.index];
				if item.selected != selected {
					item.selected = selected;
					let cell = self.cell(at.screen, fence, at.index);
					self.refresh(at.screen, fence, Some(&[cell]));
				}
			}
		}
	}

	/// 选中一个图标，其余取消。`add` 为真时只切换这一个。`None` 是全部取消。整个桌面共用一组选中。
	pub(super) fn select(&mut self, target: Option<At>, add: bool) {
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
		let Some((screen, Hit::Body(fence))) = self.hit(window, point) else {
			return;
		};
		let s = &mut self.screens[screen];
		let f = &mut s.fences[fence];
		let most = s.metrics.max_scroll(f.size(), f.items().len());
		let scroll = f.tab().scroll;
		// 连着滚时从上次的目标接着算，不丢格数。
		let target = f.scrolling.map_or(scroll, |m| m.to);
		let to = (target - delta * s.metrics.cell_height / WHEEL_DELTA as i32).clamp(0, most);
		if to != target {
			f.scrolling = Some(Roll { from: scroll, to, start: now() });
		}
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
		let (window, target, from) = (press.window, press.target, press.from);
		self.press = None;
		let paths = self.gather(target);
		if !paths.is_empty() {
			self.begin_drag_out(target, &paths, from);
			// 接下来鼠标归系统的拖放管，收不到移动和离开。
			self.pointer = None;
			self.update_hover();
			self.next = Some(Next::DragOut(window, paths));
		}
	}

	/// 弹出右键菜单。点的图标没有选中时先只选它。
	pub(super) fn context_menu(&mut self, window: HWND, point: Point, extended: bool) {
		let started = now();
		self.close_menus();
		let Some(target) = self.item_under(window, point) else {
			return;
		};
		if !self.item(target).selected {
			self.select(Some(target), false);
		}
		let paths = self.gather(target);
		if !paths.is_empty() {
			let probe = std::mem::take(&mut self.probe).to_owned();
			self.prepare_menu(Some(target), true);
			if let Some(menu) = self.ready_menu.take() {
				self.menus += 1;
				menu.show(Request { point, extended, started, probe, paths });
				self.open_menus.push(menu);
				// 接着准备下一个，连着点也不用等。
				(self.prepare_at, self.prepared, self.moved) = (Some(started + AFTER_SHOW), false, started);
			}
		}
	}

	/// 没有准备好的菜单进程就启动一个，再让它先加载这个图标的菜单。
	pub(super) fn prepare_menu(&mut self, target: Option<At>, urgent: bool) {
		let Some(watcher) = &self.watcher else {
			return;
		};
		self.prepare_at = None;
		let paths = target.map_or(Vec::new(), |at| {
			let item = self.item(at);
			if !item.selected {
				return item.path.iter().cloned().collect();
			}
			// 只是鼠标停在上面，还不能取消别处的选中。
			let origin = self.origin(at);
			self.places().into_iter().filter(|&a| self.item(a).selected && self.origin(a) == origin).filter_map(|a| self.item(a).path.clone()).collect()
		});
		let menu = self.ready_menu.get_or_insert_with(|| Menu::start(watcher.reporter.clone()));
		menu.load(paths, urgent);
		self.prepared = target.is_some();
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
			self.prepare_menu(target.filter(|_| at >= self.hover_since + DWELL), false);
		}
		let unused = self.moved + UNUSED;
		if at >= unused {
			self.ready_menu = None;
			return None;
		}
		if target.is_none() || self.prepared {
			return Some(unused);
		}
		if at < self.hover_since + DWELL {
			return Some(self.hover_since + DWELL);
		}
		self.prepare_menu(target, false);
		Some(unused)
	}

	/// 鼠标停在哪个图标上，停在标签上不算。
	pub(super) fn hovered_item(&self) -> Option<At> {
		match self.hover? {
			Under::Item(at) => Some(at),
			Under::Tab(..) => None,
		}
	}

	pub(super) fn close_menus(&self) {
		self.open_menus.iter().for_each(Menu::close);
	}

	pub(super) fn double_click(&mut self, window: HWND, point: Point) {
		if let Some((screen, Hit::Title(fence))) = self.hit(window, point) {
			self.toggle(screen, fence);
			return;
		}
		if let Some(at) = self.item_under(window, point)
			&& let Some(path) = self.item(at).path.clone()
		{
			self.opened += 1;
			// 自动测试不启动任何文件。
			if !self.isolated
				&& let Err(error) = helper::open(&path)
			{
				log(format_args!("打开文件失败：{error}"));
			}
		}
	}

	pub(super) fn handle_events(&mut self) -> Result<()> {
		while let Some(event) = EVENTS.with_borrow_mut(VecDeque::pop_front) {
			match event {
				Event::Move(window, point) => {
					MOVE_PENDING.store(false, Ordering::Release);
					// 隔离桌面上鼠标其实不在窗口里，登记以后会马上收到离开。
					if !self.isolated {
						let mut track = TRACKMOUSEEVENT { cbSize: size_of::<TRACKMOUSEEVENT>() as u32, dwFlags: TME_LEAVE, hwndTrack: window, dwHoverTime: 0 };
						let _ = unsafe { TrackMouseEvent(&mut track) };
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
					self.update_hover();
					self.start_drag_out(point);
				}
				Event::Leave => {
					self.pointer = None;
					self.lively = now() + LINGER;
					// 真实鼠标可能还在附近，由每一帧去看。
					if self.isolated {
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
					if let Some(target) = self.item_under(window, point) {
						self.moved = now();
						self.prepare_menu(Some(target), true);
					}
				}
				Event::Context(window, point, extended) => self.context_menu(window, point, extended),
				Event::DoubleClick(window, point) => self.double_click(window, point),
				Event::Lost => self.release(None)?,
				Event::Quit => self.quit = true,
			}
		}
		// 动画期间留给下一帧一起提交，每次刷新只提交一次。
		if !self.animating() {
			self.commit()?;
		}
		Ok(())
	}

	pub(super) fn hit(&self, window: HWND, point: Point) -> Option<(usize, Hit)> {
		let index = self.screens.iter().position(|s| s.input == window)?;
		let screen = &self.screens[index];
		Some((index, hit_test(&screen.order, &screen.visible(), &screen.metrics, point)))
	}

	pub(super) fn press(&mut self, window: HWND, point: Point, keys: MODIFIERKEYS_FLAGS) -> Result<()> {
		let add = keys.contains(MK_CONTROL);
		self.close_menus();
		let Some((screen, hit)) = self.hit(window, point) else {
			return Ok(());
		};
		let (Hit::Title(fence) | Hit::Chevron(fence) | Hit::Body(fence)) = hit else {
			self.press_item(window, point, add);
			return Ok(());
		};
		let s = &mut self.screens[screen];
		s.bring_to_front(fence)?;
		let local = s.local(fence, point);
		s.fences[fence].motion.press(local, now(), s.metrics.scale);
		match hit {
			Hit::Title(_) => {
				let hand = match self.script.take() {
					Some(Hand::Circle { radius, .. }) => Hand::Circle { start: now(), from: point, radius },
					Some(Hand::Line { to, seconds, .. }) => Hand::Line { start: now(), from: point, to, seconds },
					Some(Hand::Real) | None => Hand::Real,
				};
				if hand.real() {
					unsafe { SetCapture(window) };
				}
				let tab = self.tab_under(screen, fence, point);
				if let Some(tab) = tab.filter(|_| keys.contains(MK_SHIFT)) {
					self.tab_drag = Some(TabDrag { screen, fence, tab, hand });
				} else {
					let f = &self.screens[screen].fences[fence];
					self.drag = Some(Dragging { screen, fence, origin: f.bounds, from: point, tab: tab.unwrap_or(f.active), merge: None, hand });
				}
				self.update_hover();
			}
			Hit::Chevron(_) => self.toggle(screen, fence),
			Hit::Body(_) => self.press_item(window, point, add),
			Hit::Desktop => {}
		}
		Ok(())
	}

	/// 在图标上或者图标之间的空白处按下。
	fn press_item(&mut self, window: HWND, point: Point, add: bool) {
		let item = self.item_under(window, point);
		let selected = item.is_some_and(|at| self.item(at).selected);
		if let Some(target) = item {
			// 捕获鼠标，拖出分区以后也收得到移动。
			if !self.isolated {
				unsafe { SetCapture(window) };
			}
			self.press = Some(Press { window, from: point, target, deferred: selected && !add });
		}
		// 按住 Ctrl 点空白处不改变选中。
		if (item.is_some() || !add) && !(selected && !add) {
			self.select(item, add);
		}
	}

	/// 结束拖动。松开时按松开的位置落定，而不是当时的鼠标位置。
	pub(super) fn release(&mut self, point: Option<Point>) -> Result<()> {
		if let Some(press) = self.press.take()
			&& point.is_some()
		{
			let _ = unsafe { ReleaseCapture() };
			if press.deferred {
				self.select(Some(press.target), false);
			}
		}
		if self.tab_drag.take_if(|t| t.hand.real()).is_some() {
			let _ = unsafe { ReleaseCapture() };
		}
		// 松手的位置可能还没有哪一帧画过。
		if let Some(point) = point {
			self.aim(point);
		}
		self.tab_drag = None;
		let Some(d) = self.drag.take() else {
			return Ok(());
		};
		if d.hand.real() {
			let _ = unsafe { ReleaseCapture() };
		}
		let screen = &mut self.screens[d.screen];
		// 被别的窗口打断时留在当前的位置，也不合并。
		let bounds = point.map_or(screen.fences[d.fence].bounds, |point| drag_bounds(screen, &d, point));
		screen.fences[d.fence].bounds = bounds;
		screen.mark(d.fence);
		if let Some(to) = d.merge.filter(|_| point.is_some() && bounds != d.origin) {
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
		if bounds == d.origin && point.is_some() {
			self.switch_tab(d.screen, d.fence, d.tab);
		} else {
			self.update_hover();
		}
		self.keep_layout();
		Ok(())
	}

	pub(super) fn toggle(&mut self, screen: usize, fence: usize) {
		let s = &mut self.screens[screen];
		let title = s.metrics.title;
		let f = &mut s.fences[fence];
		f.collapsed = !f.collapsed;
		let to = if f.collapsed { title } else { f.bounds.height() };
		f.roll = Some(Roll { from: f.height, to, start: now() });
		f.motion.roll(now());
		// 箭头换个方向，和动画的第一帧一起提交。
		self.refresh(screen, fence, None);
		self.keep_layout();
	}
}

pub(super) fn drag_bounds(screen: &Screen, d: &Dragging, to: Point) -> Rect {
	let others: Vec<Rect> = screen.fences.iter().enumerate().filter(|&(i, _)| i != d.fence).map(|(_, f)| f.visible()).collect();
	let m = &screen.metrics;
	// 自动测试时不吸附，保证每次刷新都有位移。
	let threshold = if d.hand.real() { m.snap } else { 0 };
	drag(d.origin, d.from, to, screen.work, &others, m.gap, threshold)
}
