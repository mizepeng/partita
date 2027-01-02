//! 显示器组合、缩放比例和壁纸变了以后重新摆放，分区在显示器之间挪动。规则与 WPF 版 `Services/FenceManager.cs` 一致。

use super::*;
use crate::desktop::agent::Command as Ask;
use crate::desktop::layout::Monitor;
use crate::placement::{self, display_key, free_spot, least_size, match_displays, monitor_of, parse_display_key, pull_inside, remap, rescale};
use crate::settings::{AppSettings, FenceBounds, FenceLayout, Kept};

/// 系统改完显示器设置会连着通知好几次，安静这么久再动手。
const QUIET: f64 = 0.3;

const fn dpi(monitor: &Monitor) -> i32 {
	(monitor.scale * 96.0).round() as i32
}

/// 设置里的位置换成现在的显示器组合和缩放比例下的。返回有没有改动，和换算过、可能压住别人的分区。
pub(super) fn adapt(settings: &mut AppSettings, monitors: &[Monitor]) -> (bool, HashSet<String>) {
	let before = settings.display_key.clone();
	let remapped = switch(settings, monitors);
	let changed = before != settings.display_key;
	(fit_scale(settings, monitors) || changed, remapped)
}

/// 显示器组合变了：现在的布局记在原来的组合下，新组合以前用过的恢复当时的，没用过的按原显示器上的相对位置换算。
fn switch(settings: &mut AppSettings, monitors: &[Monitor]) -> HashSet<String> {
	let areas: Vec<Rect> = monitors.iter().map(|m| m.area).collect();
	let key = display_key(&areas);
	let mut remapped = HashSet::new();
	if monitors.is_empty() || settings.display_key.as_ref() == Some(&key) {
		return remapped;
	}
	// 旧版本的配置没有记录显示器组合，按当前的看待。
	let Some(old) = settings.display_key.replace(key.clone()) else {
		return remapped;
	};
	log(format_args!("显示器组合变化：{old} → {key}"));
	let sources = parse_display_key(&old).unwrap_or_default();
	let targets = match_displays(&sources, &areas, 0);
	for fence in &mut settings.fences {
		let (rect, edge) = (fence.bounds(), fence.roll_edge);
		let extra = fence.layout_by_display.get(&old).map_or(Kept::NONE, |l| l.extra);
		fence.layout_by_display.set(&old, FenceLayout { x: rect.left, y: rect.top, width: rect.width(), height: rect.height(), dpi: fence.layout_dpi, roll_edge: edge, extra });
		if let Some(&saved) = fence.layout_by_display.get(&key) {
			fence.set_bounds(Rect::new(saved.x, saved.y, saved.width, saved.height));
			(fence.layout_dpi, fence.roll_edge) = (saved.dpi, saved.roll_edge);
			continue;
		}
		let Some(from) = placement::nearest_display(sources.iter().copied(), rect.middle()) else {
			continue;
		};
		let (source, target) = (sources[from], &monitors[targets[from]]);
		if source == target.area {
			continue;
		}
		let (to, scaled_later) = remap(rect, source, target);
		fence.set_bounds(to);
		if !scaled_later {
			// 已经按新显示器的大小换算过，不再按缩放比例之差调一次。
			fence.layout_dpi = dpi(target);
		}
		remapped.insert(fence.id.clone());
	}
	remapped
}

/// 分区所在显示器的缩放比例和保存位置时不同：以前用过这个比例的恢复当时的布局，没用过的按比例缩放。
fn fit_scale(settings: &mut AppSettings, monitors: &[Monitor]) -> bool {
	let mut changed = false;
	let mut wanted: Vec<(usize, (Rect, i32, i32))> = Vec::new();
	for (index, fence) in settings.fences.iter_mut().enumerate() {
		let rect = fence.bounds();
		let Some(new) = monitor_of(monitors, rect).map(|m| dpi(&monitors[m])).filter(|&d| d != fence.layout_dpi) else {
			continue;
		};
		changed = true;
		let old = std::mem::replace(&mut fence.layout_dpi, new);
		// 旧版本的配置没有记录缩放比例，按当前的看待。
		if old == 0 {
			continue;
		}
		let extra = fence.bounds_by_dpi.get(&old).map_or(Kept::NONE, |b| b.extra);
		fence.bounds_by_dpi.insert(old, FenceBounds { x: rect.left, y: rect.top, width: rect.width(), height: rect.height(), extra });
		if let Some(&saved) = fence.bounds_by_dpi.get(&new) {
			fence.set_bounds(Rect::new(saved.x, saved.y, saved.width, saved.height));
		} else {
			wanted.push((index, (rect, old, new)));
		}
	}
	let items: Vec<_> = wanted.iter().map(|w| w.1).collect();
	let work = |rect: Rect| monitor_of(monitors, rect).map_or(rect, |m| monitors[m].work);
	for ((index, _), to) in wanted.into_iter().zip(rescale(&items, settings.snap_gap as f32, work)) {
		settings.fences[index].set_bounds(to);
	}
	changed
}

/// 展开的范围是 `bounds` 的分区该在哪个显示器上，画多大。标题栏那一头还看得见的不挪动，整个跑到屏幕外的拉回来。
pub(super) fn seat(bounds: Rect, visible: Rect, monitors: &[Monitor]) -> (usize, Rect) {
	let probe = Point { x: (visible.left + visible.right) / 2, y: visible.top + (visible.height() / 2).min(10) };
	let screen = placement::nearest_display(monitors.iter().map(|m| m.area), probe).unwrap_or(0);
	let (area, work) = (monitors[screen].area, monitors[screen].work);
	let least = least_size(&Metrics::new(monitors[screen].scale));
	let size = (bounds.width().max(least.0).min(area.width()), bounds.height().max(least.1).min(area.height()));
	let bounds = Rect::new(bounds.left, bounds.top, size.0, size.1);
	(screen, if area.contains(probe) { bounds } else { pull_inside(bounds, work) })
}

impl Desk {
	/// 按现在的显示器换算设置里的位置，返回换算过、可能压住别人的分区。
	pub(super) fn adapt(&mut self, monitors: &[Monitor]) -> HashSet<String> {
		let (changed, remapped) = adapt(&mut self.settings, monitors);
		if changed {
			self.save_soon();
		}
		remapped
	}
}

impl App {
	/// 系统说显示器变了。
	pub(super) fn displays_changed(&mut self) {
		self.displays_at = Some(now() + QUIET);
	}

	/// 等系统安静下来，再按新的显示器重新摆放。返回下次要看的时刻。
	pub(super) fn tend_displays(&mut self) -> Result<Option<f64>> {
		if self.wallpaper_at.take_if(|t| now() >= *t).is_some() {
			self.paper_signature = wallpaper::signature();
			self.fit_papers(true)?;
		}
		if self.displays_at.take_if(|t| now() >= *t).is_some() {
			self.follow_adapter();
			let found = match &self.pretend {
				Some(pretend) => pretend.clone(),
				// 切换途中可能一个显示器都查不到，等下一次通知。
				None => monitors().unwrap_or_default(),
			};
			if !found.is_empty() && found != self.monitors() {
				self.rearrange(&found)?;
			}
		}
		Ok([self.displays_at, self.wallpaper_at].into_iter().flatten().reduce(f64::min))
	}

	/// 按新的显示器重建画面，图标和内容都留着。
	fn rearrange(&mut self, monitors: &[Monitor]) -> Result<()> {
		// 窗口要重建，遮罩的大小也不对了。
		self.end_peek(true);
		self.leave_field();
		self.release(None)?;
		self.forget_pointer();
		self.ground();
		let before = self.monitors();
		let rescaled = before.iter().map(dpi).ne(monitors.iter().map(dpi));
		if let Some(desk) = self.desk.as_mut().filter(|_| rescaled) {
			// 资源管理器藏着的列表不会按新比例重排，要让它露出来排好再藏回去，这时先不画散放图标。
			desk.relaying = desk.settled() && !desk.icons_off;
		}
		let remapped = self.desk.as_mut().map_or_else(HashSet::new, |d| d.adapt(monitors));
		let rebuild = before.len() != monitors.len() || before.iter().zip(monitors).any(|(a, b)| (a.area, a.scale) != (b.area, b.scale));
		if rebuild {
			self.rebuild(monitors)?;
		} else {
			for (screen, monitor) in self.screens.iter_mut().zip(monitors) {
				screen.work = monitor.work;
			}
		}
		// 恢复了另一个组合下的布局时，标题栏在哪边也跟着换。
		self.restyle();
		self.part(&remapped);
		self.keep_layout();
		if rescaled {
			self.watch_portals();
		}
		if let Some(desk) = &mut self.desk {
			// 只改分辨率时资源管理器自己会重新排图标，稍后再读一次。
			let again = if desk.relaying { Ask::Relayout } else { Ask::Refresh };
			desk.send(&again);
		}
		self.lay_out();
		self.update_hover();
		log(format_args!("按新的显示器重新摆放：{} 个显示器，{} 个分区", self.screens.len(), self.screens.iter().map(|s| s.fences.len()).sum::<usize>()));
		Ok(())
	}

	fn rebuild(&mut self, monitors: &[Monitor]) -> Result<()> {
		let plans = self.take_plans(monitors);
		self.raise(monitors, plans)
	}

	/// 把全部分区从画面上拿下来，按新的显示器分好。画面留着，等新的好了再撤。
	pub(super) fn take_plans(&mut self, monitors: &[Monitor]) -> Vec<Vec<Plan>> {
		let mut plans: Vec<Vec<Plan>> = monitors.iter().map(|_| Vec::new()).collect();
		for screen in &mut self.screens {
			let metrics = screen.metrics;
			for mut plan in screen.plans() {
				if let Some(own) = self.desk.as_ref().and_then(|d| d.settings.fence(&plan.tabs[plan.active].group.id)) {
					plan.bounds = own.bounds();
				}
				let visible = plan.settled(&metrics);
				let (to, bounds) = seat(plan.bounds, visible, monitors);
				plan.bounds = bounds;
				if monitors[to].scale != metrics.scale {
					// 换了缩放比例，图标要按新的大小重取。
					plan.tabs.iter_mut().for_each(Tab::forget_icons);
				}
				plans[to].push(plan);
			}
		}
		plans
	}

	/// 照 `plans` 建好全部显示器的窗口和画面，换下现在的。
	pub(super) fn raise(&mut self, monitors: &[Monitor], plans: Vec<Vec<Plan>>) -> Result<()> {
		let live = self.screens.first().and_then(Screen::live_paper);
		self.painter.set_scales(&monitors.iter().map(|m| m.scale).collect::<Vec<_>>())?;
		let wic: IWICImagingFactory = unsafe { CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)? };
		let mut made: Vec<Screen> = Vec::new();
		for (monitor, own) in monitors.iter().zip(&plans) {
			match create_screen(&self.gpu, &self.painter, &wic, monitor, self.desk.as_ref().map(|d| &d.settings), own.clone()) {
				Ok(screen) => made.push(screen),
				Err(error) => {
					discard(&made);
					// 旧的画面上已经没有分区了，留着这一份，换了设备再来。
					self.loss.spare = Some((monitors.to_vec(), plans));
					return Err(error);
				}
			}
		}
		if live.is_some() {
			made.iter_mut().for_each(|s| s.show_live(live.clone()));
		}
		// 送画面来的消息发给旧的窗口。
		self.drop_aloft();
		let old = std::mem::replace(&mut self.screens, made);
		let done = self.take_place();
		discard(&old);
		done
	}

	/// 新的画面代替旧的。
	fn take_place(&mut self) -> Result<()> {
		for screen in &self.screens {
			transfer::accept(screen.input)?;
			transfer::accept(screen.windows()[3])?;
		}
		self.titled = false;
		self.watch_clipboard();
		self.show_veil(false);
		self.lay_out();
		self.dirty = true;
		self.commit()?;
		if self.desk.as_ref().is_none_or(|d| d.shown) {
			self.show_windows()?;
			// 新的画面上了屏幕再撤旧的，中间不会空着。
			let _ = unsafe { DwmFlush() };
		}
		Ok(())
	}

	/// 换算以后压住别的分区的，挪到最近的空位。
	pub(super) fn part(&mut self, remapped: &HashSet<String>) {
		for screen in 0..self.screens.len() {
			for fence in 0..self.screens[screen].fences.len() {
				let s = &self.screens[screen];
				let f = &s.fences[fence];
				if !remapped.contains(&f.tab().group.id) {
					continue;
				}
				let at = f.settled(&s.metrics);
				match free_spot(at, &self.neighbors(screen, fence), s.work, s.metrics.gap) {
					Some(spot) => {
						let to = f.bounds.offset(spot.left - at.left, spot.top - at.top);
						self.screens[screen].place(&self.painter, fence, to, None);
					}
					None => log(format_args!("分区「{}」换算以后压住了别的分区，没有足够的空位", f.tab().group.title)),
				}
			}
		}
		self.dirty = true;
	}

	/// 把跑出屏幕、压在任务栏下面的分区收进最近的工作区，再避开别的分区。返回挪了几个。
	pub(super) fn reset_positions(&mut self) -> Result<usize> {
		let monitors = self.monitors();
		let inside = |x: i32, y: i32| monitors.iter().any(|m| m.work.contains(Point { x, y }));
		let mut moved = 0;
		for number in self.screens.iter().flat_map(|s| &s.fences).map(|f| f.tab().number).collect::<Vec<_>>() {
			let (mut screen, mut fence, _) = self.locate(number);
			let s = &self.screens[screen];
			let at = s.fences[fence].settled(&s.metrics);
			// 跨在两个显示器上的不算跑出去。
			if inside(at.left, at.top) && inside(at.right - 1, at.top) && inside(at.left, at.bottom - 1) && inside(at.right - 1, at.bottom - 1) {
				continue;
			}
			let to = monitor_of(&monitors, at).unwrap_or(screen);
			if to != screen {
				let bounds = s.fences[fence].bounds;
				fence = self.hand_over(screen, fence, to, bounds)?;
				screen = to;
			}
			let s = &self.screens[screen];
			let at = s.fences[fence].settled(&s.metrics);
			let pulled = pull_inside(at, s.work);
			let spot = free_spot(pulled, &self.neighbors(screen, fence), s.work, s.metrics.gap).unwrap_or(pulled);
			let bounds = s.fences[fence].bounds.offset(spot.left - at.left, spot.top - at.top);
			self.screens[screen].place(&self.painter, fence, bounds, None);
			moved += 1;
		}
		log(format_args!("重置分区位置：拉回 {moved} 个分区"));
		if moved > 0 {
			self.dirty = true;
			self.keep_layout();
		}
		Ok(moved)
	}

	/// 把一个分区交给另一个显示器，放在 `bounds`。返回它在那里的编号。
	pub(super) fn hand_over(&mut self, from: usize, fence: usize, to: usize, bounds: Rect) -> Result<usize> {
		self.forget_pointer();
		let rescaled = self.screens[from].metrics.scale != self.screens[to].metrics.scale;
		let mut taken = self.screens[from].give(&self.gpu, &self.painter, fence)?;
		taken.bounds = bounds;
		if rescaled {
			taken.tabs.iter_mut().for_each(Tab::forget_icons);
		}
		let new = self.screens[to].receive(&self.gpu, &self.painter, taken)?;
		// 正拖着它的话，后面看鼠标在哪里时要认得出新的编号。
		if let Some(d) = self.drag.as_mut().filter(|d| (d.screen, d.fence) == (from, fence)) {
			(d.screen, d.fence) = (to, new);
		} else if let Some(d) = self.drag.as_mut().filter(|d| d.screen == from && d.fence > fence) {
			// 少了一个，后面的编号往前挪。
			d.fence -= 1;
		}
		let fence = new;
		if rescaled {
			(0..self.screens[to].fences[fence].tabs.len()).for_each(|tab| self.watch_again(to, fence, tab));
			self.lay_out();
		}
		self.dirty = true;
		Ok(fence)
	}

	/// 拖着分区的鼠标到了另一个显示器上，分区跟过去。大小按两边的缩放比例换算，鼠标仍抓着原来的地方。
	pub(super) fn cross(&mut self, cursor: Point) -> Result<()> {
		self.drag.iter_mut().for_each(|d| d.note(cursor));
		let Some(d) = self.drag.as_ref().filter(|d| d.moved && !d.sides.any() && !self.screens[d.screen].fences[d.fence].locked) else {
			return Ok(());
		};
		let (from, fence) = (d.screen, d.fence);
		let to = placement::nearest_display(self.screens.iter().map(|s| s.area), cursor).unwrap_or(from);
		if to == from {
			return Ok(());
		}
		self.hide_guides();
		self.screens[from].unlink(now());
		if let Some(merge) = self.drag.as_mut().and_then(|d| d.merge.take()) {
			self.hint_merge(from, merge, None);
		}
		let Some(d) = &self.drag else {
			return Ok(());
		};
		let s = &self.screens[from];
		// 画面还停在上一次的位置，从按下的地方算到现在。
		let bounds = d.bounds.offset(cursor.x - d.from.x, cursor.y - d.from.y);
		let (shown, ratio) = (s.fences[fence].visible(), f64::from(self.screens[to].metrics.scale / s.metrics.scale));
		let along = |cursor: i32, edge: i32| cursor + (f64::from(edge - cursor) * ratio).round() as i32;
		let scaled = Rect { left: along(cursor.x, bounds.left), top: along(cursor.y, bounds.top), right: along(cursor.x, bounds.right), bottom: along(cursor.y, bounds.bottom) };
		let origin = d.origin.unwrap_or((from, d.bounds));
		// 回到原来的显示器时大小正好还原，不留下来回换算的误差。
		let scaled = if origin.0 == to { Rect::new(scaled.left, scaled.top, origin.1.width(), origin.1.height()) } else { scaled };
		let fence = self.hand_over(from, fence, to, scaled)?;
		let f = &self.screens[to].fences[fence];
		let (now_shown, bounds, fitted) = (f.visible(), f.bounds, f.fitted);
		if let Some(d) = &mut self.drag {
			(d.shown, d.bounds, d.fitted, d.from) = (now_shown, bounds, fitted, cursor);
			d.origin = Some(origin);
		}
		log(format_args!("分区从第 {} 个显示器拖到第 {} 个，{}×{} → {}×{}", from + 1, to + 1, shown.width(), shown.height(), now_shown.width(), now_shown.height()));
		Ok(())
	}

	/// 桌面壁纸换了。换的途中文件可能还没写完，稍等再读。
	pub(super) fn wallpaper_changed(&mut self) {
		self.wallpaper_at = Some(now() + QUIET);
	}

	/// 备好各个分区要用的壁纸：玻璃用原样的，毛玻璃用模糊的，没有分区用的就放掉。`again` 是壁纸换了，都要重读。
	pub(super) fn fit_papers(&mut self, again: bool) -> Result<()> {
		let radius = softness(self.desk.as_ref().map(|d| &d.settings));
		if !again && self.screens.iter().all(|s| s.supplied(radius)) {
			return Ok(());
		}
		let wic: IWICImagingFactory = unsafe { CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)? };
		for screen in &mut self.screens {
			let papers = papers(&self.gpu, &wic, screen.area, radius, screen.wanted(radius, again))?;
			screen.set_papers(papers, radius, again);
		}
		self.dirty = true;
		Ok(())
	}
}

/// 撤掉这些画面和它们的窗口。
fn discard(screens: &[Screen]) {
	for window in screens.iter().flat_map(|s| s.windows().into_iter().chain([s.ground])) {
		transfer::refuse(window);
		let _ = unsafe { DestroyWindow(window) };
	}
}

fn softness(settings: Option<&AppSettings>) -> f64 {
	settings.map_or(6.0, |s| s.blur_radius.max(1.0))
}

/// 读出原样的和模糊的壁纸，不要的不读。
fn papers(gpu: &Gpu, wic: &IWICImagingFactory, area: Rect, radius: f64, (sharp, soft): (bool, bool)) -> Result<Papers> {
	let blurred = |radius| {
		// 读不出来时毛玻璃就是半透明的。
		wallpaper::blurred(gpu, wic, area, radius).inspect_err(|error| log(format_args!("壁纸没有模糊成：{error}"))).ok()
	};
	Ok(Papers { sharp: sharp.then(|| wallpaper::load(gpu, wic, area)).transpose()?, soft: soft.then(|| blurred(radius)) })
}

/// 建一个显示器的窗口和画面，先不显示。
pub(super) fn create_screen(gpu: &Gpu, painter: &Painter, wic: &IWICImagingFactory, monitor: &Monitor, settings: Option<&AppSettings>, plans: Vec<Plan>) -> Result<Screen> {
	let radius = softness(settings);
	let papers = papers(gpu, wic, monitor.area, radius, needs(plans.iter().flat_map(|p| &p.tabs)))?;
	let ground = create_ground(monitor.area)?;
	let (canvas, input) = create_windows(monitor.area, false).inspect_err(|_| destroy(&[ground]))?;
	let front = create_windows(monitor.area, true).inspect_err(|_| destroy(&[ground, canvas, input]))?;
	let metrics = Metrics::new(monitor.scale).with_gap(settings.map_or(0.0, |s| s.snap_gap)).with_line(painter.fence_line(monitor.scale));
	let setup = Setup { ground, canvas, input, front, area: monitor.area, work: monitor.work, metrics, line: settings.and_then(manage::hidden_line) };
	Screen::new(gpu, painter, setup, papers, radius, plans).inspect_err(|_| destroy(&[ground, canvas, input, front.0, front.1]))
}

fn destroy(windows: &[HWND]) {
	for &window in windows {
		let _ = unsafe { DestroyWindow(window) };
	}
}

#[cfg(test)]
mod tests {
	use super::*;
	use crate::settings::FenceSettings;

	const LAPTOP: Monitor = Monitor { area: Rect::new(0, 0, 1000, 800), work: Rect::new(0, 0, 1000, 760), scale: 1.0 };
	const WIDE: Monitor = Monitor { area: Rect::new(1000, 0, 2000, 1000), work: Rect::new(1000, 0, 2000, 960), scale: 1.5 };

	fn with(fences: Vec<FenceSettings>) -> AppSettings {
		let mut settings = AppSettings::default();
		settings.fences = fences;
		settings
	}

	fn at(x: i32, y: i32, width: i32, height: i32, layout_dpi: i32) -> FenceSettings {
		FenceSettings { x, y, width, height, layout_dpi, ..Default::default() }
	}

	#[test]
	fn unplugged_display_layout_comes_back() {
		let mut settings = with(vec![at(100, 100, 300, 200, 96), at(1600, 300, 600, 400, 144)]);
		assert_eq!(adapt(&mut settings, &[LAPTOP, WIDE]), (true, HashSet::new()));
		assert_eq!(adapt(&mut settings, &[LAPTOP, WIDE]), (false, HashSet::new()));
		let moved = adapt(&mut settings, &[LAPTOP]).1;
		assert_eq!((settings.fences[0].bounds(), moved.len()), (Rect::new(100, 100, 300, 200), 1));
		// 按两个显示器的大小换算，不再按缩放比例调一次。
		assert_eq!((settings.fences[1].bounds(), settings.fences[1].layout_dpi), (Rect::new(300, 228, 300, 304), 96));
		assert!(adapt(&mut settings, &[LAPTOP, WIDE]).1.is_empty());
		assert_eq!((settings.fences[1].bounds(), settings.fences[1].layout_dpi), (Rect::new(1600, 300, 600, 400), 144));
	}

	#[test]
	fn changed_scale_resizes_and_remembers() {
		let mut settings = with(vec![at(0, 100, 200, 200, 96)]);
		adapt(&mut settings, &[LAPTOP]);
		let bigger = Monitor { scale: 1.5, ..LAPTOP };
		assert!(adapt(&mut settings, &[bigger]).0);
		assert_eq!((settings.fences[0].bounds().width(), settings.fences[0].x), (300, 0));
		settings.fences[0].x = 40;
		adapt(&mut settings, &[LAPTOP]);
		assert_eq!(settings.fences[0].bounds(), Rect::new(0, 100, 200, 200));
		adapt(&mut settings, &[bigger]);
		assert_eq!(settings.fences[0].x, 40);
	}

	#[test]
	fn lost_fences_are_seated_back() {
		let seat = |r: Rect| seat(r, r, &[LAPTOP, WIDE]);
		assert_eq!(seat(Rect::new(-50, 700, 300, 200)), (0, Rect::new(-50, 700, 300, 200)));
		assert_eq!(seat(Rect::new(4000, 100, 300, 200)), (1, Rect::new(2700, 100, 300, 200)));
		assert_eq!(seat(Rect::new(1200, -500, 300, 200)), (1, Rect::new(1200, 0, 300, 200)));
	}
}
