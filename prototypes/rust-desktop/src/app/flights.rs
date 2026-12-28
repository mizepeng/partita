//! 图标的起飞和落地：整理时飞进分区，删除分区时飞回桌面，启动时从资源管理器排的原处飞到各自的位置。

use super::*;
use crate::desktop::layout;
use crate::flight::{DURATION, Flight, GROUP_STAGGER, SHADOW, STAGGER, Sprite, centered};
use crate::motion::glow_color;
use crate::text::fold;

/// 落地比算好的晚一点再换成真正的图标，免得还差最后一帧。
const SETTLE: f64 = 0.02;
/// 启动时先等资源管理器的图标藏好再起飞，不然原处会露出两个。
const LIFT_AFTER: f64 = 0.1;

/// 已经交给合成器去飞的一个图标。
pub(super) struct Flying {
	key: String,
	/// 飞向哪个标签，空的是飞向桌面。
	number: Option<usize>,
	lands: f64,
	/// 落在分区里看得见的地方时，怎么飞的、图标是什么颜色，照在玻璃上用。
	lit: Option<(Flight, [f32; 3])>,
	/// 画成了色团。
	pub(super) hidden: bool,
	/// 经过几个显示器就有几个，丢弃时从画面上拿走。
	_sprites: Vec<Sprite>,
}

/// 已经归入分区、还留在桌面原处等着起飞的图标。
pub(super) struct Boarding {
	pub(super) at: f64,
	pub(super) key: String,
	pub(super) number: usize,
	pub(super) from: Rect,
	/// 图标在大图里的序号和边长。
	pub(super) place: usize,
	pub(super) size: i32,
}

/// 从分区里拿起来、要飞回桌面的图标。看不到它时没有起点，从分区中央飞。
pub(super) struct Homing {
	key: String,
	from: Option<Rect>,
	place: usize,
	size: i32,
}

impl Flying {
	pub(super) const fn number(&self) -> Option<usize> {
		self.number
	}
}

pub(super) fn item_key(item: &Item) -> String {
	fold(&item.path.as_deref().unwrap_or(Path::new("")).to_string_lossy())
}

impl App {
	pub(super) fn flying(&self) -> bool {
		!self.flying.is_empty() || !self.boarding.is_empty()
	}

	/// 这些标签里还有图标没落地。
	pub(super) fn expecting(&self, numbers: &[usize]) -> bool {
		self.flying.iter().filter_map(|f| f.number).chain(self.boarding.iter().map(|b| b.number)).any(|n| numbers.contains(&n))
	}

	/// 能不能播放飞行动画。
	pub(super) fn can_fly(&self) -> bool {
		self.desk.as_ref().is_some_and(|d| d.settings.flight_animation && d.shown && !d.icons_off && !d.relaying) && !self.veil.any()
	}

	/// 一个图标起飞。画面上先有它，再藏起真正的那个，中间不会空着。
	pub(super) fn launch(&mut self, key: String, number: Option<usize>, flight: &Flight, (place, size): (usize, i32)) -> Result<()> {
		let scale = self.screens.iter().find(|s| s.area.intersect(flight.from).is_some()).map_or(1.0, |s| s.metrics.scale);
		let pad = (SHADOW * scale).round() as i32;
		let surface = self.gpu.create_surface(size + 2 * pad, size + 2 * pad)?;
		let hidden = self.hides_flight(number);
		self.painter.paint_flying(&surface, place, size, pad, scale, hidden)?;
		let reach = flight.reach();
		let mut sprites = Vec::new();
		for screen in self.screens.iter().filter(|s| s.area.intersect(reach).is_some()) {
			sprites.push(Sprite::new(&self.gpu, screen.sky()?, &surface, flight, size, pad)?);
		}
		let start = now() + flight.delay;
		let lit = number.filter(|_| !flight.fade_out && !self.private()).map(|number| (number, glow_color(self.painter.icon_tint(size, place))));
		if let Some((number, color)) = lit
			&& let Some((screen, fence, _)) = self.find_tab(number)
		{
			self.screens[screen].fences[fence].motion.fly(*flight, start, color);
			self.lively = now() + LINGER;
		}
		self.flying.push(Flying { key, number, lands: start + DURATION + SETTLE, lit: lit.map(|(_, color)| (*flight, color)), hidden, _sprites: sprites });
		self.dirty = true;
		Ok(())
	}

	/// 这些图标是不是先不画，由飞行的接替。
	pub(super) fn set_away(&mut self, keys: &[String], away: bool) {
		self.veiled |= away;
		let Some(desk) = &mut self.desk else {
			return;
		};
		for key in keys {
			if away {
				desk.away.insert(key.clone());
			} else {
				desk.away.remove(key);
			}
		}
		for s in 0..self.screens.len() {
			self.dirty |= self.screens[s].loose.set_away(keys, away);
			for f in 0..self.screens[s].fences.len() {
				let active = self.screens[s].fences[f].active;
				let mut cells = Vec::new();
				for t in 0..self.screens[s].fences[f].tabs.len() {
					let tab = &mut self.screens[s].fences[f].tabs[t];
					if tab.group.desktop {
						cells.extend(tab.set_away(keys, away).into_iter().filter(|_| t == active));
					}
				}
				if !cells.is_empty() {
					let areas: Vec<Rect> = cells.into_iter().map(|index| self.cell(s, f, index)).filter(|r| !r.is_empty()).collect();
					self.refresh(s, f, Some(&areas));
				}
			}
		}
	}

	/// 图标图像在屏幕上的位置。分区卷起了、藏着，标签没显示，或者图标要滚动才看得到时为空。
	fn picture_in(&self, number: usize, key: &str) -> Option<Rect> {
		let (screen, fence, tab) = self.find_tab(number)?;
		let s = &self.screens[screen];
		let f = &s.fences[fence];
		if f.active != tab || f.rolled_up || f.away() {
			return None;
		}
		let (frame, whole) = (s.frame(fence), f.whole());
		let index = f.items().iter().position(|i| item_key(i) == key)?;
		let picture = frame.picture(frame.cell(&f.flow, f.tab().scroll, index));
		frame.view().encloses(picture).then(|| picture.offset(whole.left, whole.top))
	}

	/// 看不到格子时飞向哪里：没显示的标签飞向标题栏上的那个标签，其余飞向整个分区。
	fn landing(&self, number: usize) -> Rect {
		let Some((screen, fence, tab)) = self.find_tab(number) else {
			return self.screens[0].work;
		};
		let s = &self.screens[screen];
		let (f, whole) = (&s.fences[fence], s.fences[fence].whole());
		let shown = f.active != tab && !f.away();
		f.strips.get(tab).filter(|_| shown).map_or_else(|| f.visible(), |r| r.offset(whole.left, whole.top))
	}

	/// 散放图标的图像位置和它的图标。
	pub(super) fn loose_picture(&self, key: &str) -> Option<(Rect, Option<usize>)> {
		self.screens.iter().filter(|s| !s.loose.hidden()).find_map(|s| {
			let index = s.loose.icons().iter().position(|i| item_key(&i.item) == key)?;
			Some((s.loose.picture(index), s.loose.icons()[index].item.icon))
		})
	}

	/// 按先后处理落地和起飞，返回下次要看的时刻。
	pub(super) fn tend_flights(&mut self) -> Result<Option<f64>> {
		let at = now();
		let (landed, flying) = std::mem::take(&mut self.flying).into_iter().partition(|f| at >= f.lands);
		self.flying = flying;
		if !landed.is_empty() {
			let keys: Vec<String> = Vec::from_iter(landed.iter().map(|f: &Flying| f.key.clone()));
			self.set_away(&keys, false);
			self.dirty = true;
			for f in &landed {
				self.touch_down(f, at);
			}
		}
		while self.boarding.front().is_some_and(|b| at >= b.at) {
			let b = self.boarding.pop_front().expect("刚看过");
			if let Some(desk) = &mut self.desk {
				desk.departing.remove(&b.key);
			}
			for screen in &mut self.screens {
				screen.loose.remove(&b.key);
			}
			// 起飞时才定落点，这时分区已经排好。
			let target = self.picture_in(b.number, &b.key);
			let to = target.unwrap_or_else(|| centered(self.landing(b.number), b.from.width() / 2, b.from.height() / 2));
			let flight = Flight { fade_out: target.is_none(), ..Flight::new(b.from, to, 0.0) };
			self.launch(b.key, Some(b.number), &flight, (b.place, b.size))?;
		}
		let tidy = self.tend_tidy()?;
		let next = self.flying.iter().map(|f| f.lands).chain(self.boarding.front().map(|b| b.at)).chain(tidy);
		Ok(next.reduce(f64::min))
	}

	/// 图标落在玻璃上，荡开一圈水波，亮一下。落点按现在的格子算，路上只决定力度。
	fn touch_down(&mut self, flying: &Flying, at: f64) {
		let Some((number, (flight, color))) = flying.number.zip(flying.lit) else {
			return;
		};
		let Some(((screen, fence, _), picture)) = self.find_tab(number).zip(self.picture_in(number, &flying.key)) else {
			return;
		};
		let s = &mut self.screens[screen];
		let middle = s.local(fence, Point { x: (picture.left + picture.right) / 2, y: (picture.top + picture.bottom) / 2 });
		let (scale, response) = (s.metrics.scale, s.fences[fence].skin().material.velocity_response);
		s.fences[fence].motion.touch_down(middle, picture.width() as f32, flight.energy(1.0, scale, response), color, at, scale);
		self.lively = at + LINGER;
	}

	/// 不飞了，全部直接落地。
	pub(super) fn ground(&mut self) {
		if !self.flying() {
			return;
		}
		self.flying.clear();
		self.boarding.clear();
		if let Some(desk) = &mut self.desk {
			desk.departing.clear();
			let keys: Vec<String> = desk.away.iter().cloned().collect();
			self.set_away(&keys, false);
		}
		self.lay_out();
	}

	/// 删除分区之前，记下里面的图标各在哪里。
	pub(super) fn lift_icons(&self, number: usize) -> Vec<Homing> {
		let Some((screen, fence, tab)) = self.find_tab(number).filter(|_| self.can_fly()) else {
			return Vec::new();
		};
		let f = &self.screens[screen].fences[fence];
		if f.active != tab || !f.tabs[tab].group.desktop {
			return Vec::new();
		}
		let size = icon_size(&self.screens[screen], f.tab());
		let lift = |item: &Item| item.icon.filter(|_| !item.away).map(|place| (item_key(item), place));
		f.items().iter().filter_map(lift).map(|(key, place)| Homing { from: self.picture_in(number, &key), key, place, size }).collect()
	}

	/// 分区已经删掉，图标依次飞回桌面上的格子。`fence` 是分区原来的范围。
	pub(super) fn fly_home(&mut self, icons: Vec<Homing>, fence: Rect) -> Result<()> {
		let mut away = Vec::new();
		for (i, icon) in icons.into_iter().enumerate() {
			// 桌面上没有它时不飞，文件可能刚被删掉。
			let Some((to, _)) = self.loose_picture(&icon.key) else {
				continue;
			};
			let from = icon.from.unwrap_or_else(|| centered(fence, to.width(), to.height()));
			let flight = Flight { fade_in: icon.from.is_none(), ..Flight::new(from, to, i as f64 * STAGGER) };
			away.push(icon.key.clone());
			self.launch(icon.key, None, &flight, (icon.place, icon.size))?;
		}
		self.set_away(&away, true);
		Ok(())
	}

	/// 接管桌面的那一刻，图标从资源管理器排的原处飞到自己的位置，散放的换了格子也一起飞。
	pub(super) fn fly_in(&mut self) -> Result<()> {
		let monitors = self.monitors();
		let Some((desk, snapshot)) = self.desk.as_ref().filter(|d| d.settings.flight_animation && !d.icons_off && !self.veil.any()).and_then(|d| Some((d, d.snapshot.as_ref()?))) else {
			return Ok(());
		};
		// 资源管理器把每个图标画在哪里。
		let places: HashMap<String, Rect> = snapshot
			.items
			.iter()
			.map(|entry| {
				let cell = snapshot.cell(&monitors, entry.at);
				let scale = layout::nearest(&monitors, cell).map_or(1.0, |m| m.scale);
				let look = self.painter.loose_look(snapshot.spacing, snapshot.icon_size, scale);
				(fold(&entry.key), look.picture().offset(cell.x, cell.y))
			})
			.collect();
		let auto_arrange = snapshot.auto_arrange;
		// 没显示的标签也飞，飞向标题栏上的标签。
		let mut groups = Vec::new();
		for (s, f) in self.screens.iter().flat_map(|s| s.order.iter().map(move |&i| (s, &s.fences[i]))) {
			for tab in f.tabs.iter().filter(|t| t.group.desktop) {
				let found = tab.group.items.iter().filter_map(|i| Some((item_key(i), i.icon?))).filter_map(|(key, place)| Some((*places.get(&key)?, key, place)));
				groups.push((tab.number, icon_size(s, tab), found.collect::<Vec<_>>()));
			}
		}
		let settling: Vec<(String, Rect, Rect, usize, i32)> = self
			.screens
			.iter()
			.flat_map(|s| s.loose.icons().iter().enumerate().map(move |(i, icon)| (item_key(&icon.item), s.loose.picture(i), icon.item.icon, s.loose.look().icon)))
			.filter_map(|(key, to, icon, size)| Some((*places.get(&key)?, key, to, icon?, size)))
			.filter(|(from, _, to, ..)| auto_arrange && from != to)
			.map(|(from, key, to, place, size)| (key, from, to, place, size))
			.collect();
		debug_assert!(desk.away.is_empty());
		let (mut away, mut departures, mut start) = (Vec::new(), Vec::new(), LIFT_AFTER);
		for (number, size, icons) in groups.into_iter().filter(|g| !g.2.is_empty()) {
			for (i, (from, key, place)) in icons.into_iter().enumerate() {
				let target = self.picture_in(number, &key);
				let to = target.unwrap_or_else(|| centered(self.landing(number), from.width() / 2, from.height() / 2));
				let delay = start + i as f64 * STAGGER;
				departures.push((from, delay));
				away.push(key.clone());
				self.launch(key, Some(number), &Flight { fade_out: target.is_none(), ..Flight::new(from, to, delay) }, (place, size))?;
			}
			start += GROUP_STAGGER;
		}
		let incoming = away.len();
		for (key, from, to, place, size) in settling {
			// 格子上还停着要飞进分区的图标时，跟它同时出发。
			let delay = departures.iter().filter(|d| d.0.intersect(to).is_some()).map(|d| d.1).fold(LIFT_AFTER, f64::max);
			away.push(key.clone());
			self.launch(key, None, &Flight::new(from, to, delay), (place, size))?;
		}
		if !away.is_empty() {
			log(format_args!("启动动画：{incoming} 个图标飞进分区，{} 个散放图标换格子", away.len() - incoming));
		}
		self.set_away(&away, true);
		Ok(())
	}
}
