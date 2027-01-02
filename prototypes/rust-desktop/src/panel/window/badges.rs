//! 「角标」页：跟随系统，或者自己排处理程序的次序。

use std::cell::RefCell;
use std::collections::HashMap;

use windows::Win32::UI::WindowsAndMessaging::IDC_SIZENS;

use super::super::parts::*;
use super::general::{mark, switch};
use super::*;
use crate::badges::{Installed, SYSTEM};
use crate::settings::{OverlayHandler, OverlayMode};

/// 本机装了哪些处理程序。要逐个创建来问，只在用自定义次序时查，一个窗口只查一次。
#[derive(Default)]
pub struct Survey {
	handlers: Option<Vec<Installed>>,
	asking: bool,
	/// 正在拖的一行，和拖成的次序，都是标识。
	drag: Option<(String, Vec<String>)>,
	/// 列出来的系统角标的小图，取不到的是空的。
	images: RefCell<HashMap<i32, Option<Rc<Picture>>>>,
}

impl Survey {
	fn find(&self, id: &str) -> Option<&Installed> {
		self.handlers.as_ref()?.iter().find(|h| text::same(&h.id, id))
	}

	/// 已经查到本机装了哪些。
	pub fn ready(&self) -> bool {
		self.handlers.is_some()
	}

	/// 能不能勾上。处理程序要真的提供了角标才行。
	fn usable(&self, id: &str) -> bool {
		id == SYSTEM || self.find(id).is_some_and(Installed::provides)
	}
}

/// 按本机装了的整理一遍名单。空的名单按系统的优先级生成，「系统角标」排最后；
/// 新装的插在「系统角标」前面，已经卸载的去掉。
fn arranged(list: &[OverlayHandler], installed: &[Installed]) -> Vec<OverlayHandler> {
	let known = |id: &str| id == SYSTEM || installed.iter().any(|h| text::same(&h.id, id));
	let mut result: Vec<OverlayHandler> = list.iter().filter(|h| known(&h.id)).cloned().collect();
	let mut fresh: Vec<&Installed> = installed.iter().filter(|h| !list.iter().any(|l| text::same(&l.id, &h.id))).collect();
	// 同一优先级的保持注册表里的先后。
	fresh.sort_by_key(|h| h.priority);
	let at = result.iter().position(|h| h.id == SYSTEM).unwrap_or(result.len());
	result.splice(at..at, fresh.into_iter().map(|h| OverlayHandler { id: h.id.clone(), enabled: h.provides(), ..Default::default() }));
	if !result.iter().any(|h| h.id == SYSTEM) {
		result.push(OverlayHandler { id: SYSTEM.to_owned(), enabled: true, ..Default::default() });
	}
	result
}

/// 拖着 `id` 到了 `y`，越过哪一行的中线就排到哪里。`middles` 是各行现在的中线。
fn dragged(order: &[String], id: &str, y: f32, middles: &[f32]) -> Vec<String> {
	let mut rest: Vec<String> = order.iter().filter(|o| *o != id).cloned().collect();
	let above = order.iter().zip(middles).filter(|(o, middle)| *o != id && y > **middle).count();
	rest.insert(above, id.to_owned());
	rest
}

/// 把手的名字，拖的时候按它找各行在哪。
fn grip_name(id: &str) -> String {
	format!("{} · {id}", t::drag_to_reorder())
}

impl Window {
	fn custom(&self) -> bool {
		self.settings.overlay_mode == OverlayMode::Custom
	}

	pub(super) fn look_for_handlers(&mut self) {
		if !self.custom() {
			return;
		}
		if let Some(installed) = &self.badges.handlers {
			let list = arranged(&self.settings.custom_overlay_handlers, installed);
			return self.change(|s| s.custom_overlay_handlers = list);
		}
		let Some(poster) = self.poster.filter(|_| !self.badges.asking) else {
			return;
		};
		self.badges.asking = true;
		std::thread::spawn(move || {
			use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx};
			let _ = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
			poster.send(crate::badges::survey());
		});
	}

	pub(super) fn found_handlers(&mut self, handlers: Vec<Installed>) {
		self.badges.asking = false;
		self.badges.handlers = Some(handlers);
		self.look_for_handlers();
	}

	fn badge_image(&self, index: i32) -> Option<Rc<Picture>> {
		const SIDE: i32 = 48;
		let load = || crate::badges::system_picture(index).inspect_err(|error| log(format_args!("〔角标〕取不到图像：{error}"))).ok().map(|p| Rc::new(Picture::new(SIDE as u32, SIDE as u32, p.shrink(SIDE).pixels)));
		self.badges.images.borrow_mut().entry(index).or_insert_with(load).clone()
	}

	/// 三项系统角标分别显示不显示。
	fn built_in(&self) -> [bool; 3] {
		let s = &self.settings;
		[s.show_shortcut_arrows, s.show_share_overlay, s.show_other_system_overlays]
	}

	fn set_built_in(&mut self, on: bool) {
		self.change(|s| (s.show_shortcut_arrows, s.show_share_overlay, s.show_other_system_overlays) = (on, on, on));
	}

	/// 还有没有能勾上的，或者能去掉的。
	pub(super) fn can_select(&self, on: bool) -> bool {
		let others = self.settings.custom_overlay_handlers.iter().filter(|h| h.id != SYSTEM);
		self.badges.ready() && (self.built_in().iter().any(|&shown| shown != on) || others.into_iter().any(|h| h.enabled != on && (!on || self.badges.usable(&h.id))))
	}

	fn set_all(&mut self, on: bool) {
		let mut list = self.settings.custom_overlay_handlers.clone();
		for handler in list.iter_mut().filter(|h| h.id != SYSTEM && (!on || self.badges.usable(&h.id))) {
			handler.enabled = on;
		}
		self.set_built_in(on);
		self.change(|s| s.custom_overlay_handlers = list);
	}

	fn drag_handler(&mut self, id: &str, touch: Touch) {
		if matches!(touch.phase, Phase::Hover | Phase::Leave) {
			return;
		}
		let y = touch.area.y + touch.y;
		let order = match self.badges.drag.take() {
			Some((_, order)) => order,
			None => self.settings.custom_overlay_handlers.iter().map(|h| h.id.clone()).collect(),
		};
		let middles: Vec<f32> = order.iter().map(|o| window::place(&grip_name(o)).map_or(f32::INFINITY, |a| a.middle().1)).collect();
		let order = if touch.phase == Phase::Down { order } else { dragged(&order, id, y, &middles) };
		if touch.phase == Phase::Up {
			let place = |h: &OverlayHandler| order.iter().position(|o| *o == h.id);
			return self.change(|s| s.custom_overlay_handlers.sort_by_key(place));
		}
		self.badges.drag = Some((id.to_owned(), order));
	}

	/// 「系统角标」和它下面的三项。
	fn built_in_rows(&self) -> N {
		let states = self.built_in();
		let all = states.iter().all(|&on| on);
		let whole = if all || !states.iter().any(|&on| on) { Some(all) } else { None };
		let seen = self.state.seen.iter().map(|(index, path)| {
			let image = self.badge_image(*index).map_or_else(nothing, |p| picture(p, 16.0, 16.0).margin(0.0, 0.0, 6.0, 0.0));
			row(vec![image.at(Align::Center), hint(t::overlay_seen_item(*index as usize, path)).margin(0.0, 0.0, 0.0, 0.0).fill().at(Align::Center)]).margin(0.0, 2.0, 0.0, 0.0)
		});
		let seen = column(seen.collect()).margin(28.0, 2.0, 0.0, 0.0);
		let parts = column(vec![
			mark(t::overlay_shortcut_arrow(), t::overlay_shortcut_arrow_hint(), states[0], |s, on| s.show_shortcut_arrows = on).margin(0.0, 6.0, 0.0, 0.0),
			mark(t::overlay_share(), t::overlay_share_hint(), states[1], |s, on| s.show_share_overlay = on).margin(0.0, 6.0, 0.0, 0.0),
			mark(t::overlay_other_system(), t::overlay_other_system_hint(), states[2], |s, on| s.show_other_system_overlays = on).margin(0.0, 6.0, 0.0, 0.0),
			column(vec![hint(t::overlay_seen()).margin(28.0, 0.0, 0.0, 0.0), seen]).when(!self.state.seen.is_empty()),
		]);
		column(vec![
			// 半选的时候点一下是全勾上。
			check(whole, words(t::system_overlays(), t::system_overlays_hint()), move |w: &mut Self| w.set_built_in(!all)).named(t::system_overlays()),
			parts.margin(28.0, 0.0, 0.0, 0.0),
		])
	}

	fn handler_row(&self, handler: &OverlayHandler) -> N {
		let id = handler.id.clone();
		let grip = Node { role: Role::Touch(Rc::new({ let id = id.clone(); move |w: &mut Self, touch| w.drag_handler(&id, touch) })), ..stack(vec![glyph('\u{E76F}', 16.0)]) };
		let content = if id == SYSTEM {
			self.built_in_rows()
		} else {
			let (name, state) = self.badges.find(&id).map_or((id.as_str(), t::overlay_state_unknown()), |h| (h.name.as_str(), t::overlay_state(h.state)));
			let on = handler.enabled;
			let act = {
				let id = id.clone();
				move |w: &mut Self| {
					w.change(|s| {
						if let Some(handler) = s.custom_overlay_handlers.iter_mut().find(|h| h.id == id) {
							handler.enabled = !on;
						}
					});
				}
			};
			let usable = on || self.badges.usable(&id);
			check(on, words(name, state), act).named(name).tip(&id).enabled(usable).faint(if usable { 1.0 } else { 0.5 })
		};
		let held = self.badges.drag.as_ref().is_some_and(|(dragging, _)| *dragging == id);
		let key = {
			use std::hash::{Hash, Hasher};
			let mut hasher = std::hash::DefaultHasher::new();
			id.hash(&mut hasher);
			hasher.finish()
		};
		row(vec![grip.padding(4.0, 6.0, 10.0, 6.0).pointer(IDC_SIZENS).tip(t::drag_to_reorder()).named(grip_name(&id)).at(Align::Center), content.fill().at(Align::Center)])
			.padding(0.0, 2.0, 0.0, 2.0)
			.faint(if held { 0.6 } else { 1.0 })
			.keyed(key)
	}

	fn order_card(&self) -> N {
		let handlers = &self.settings.custom_overlay_handlers;
		let rows: Vec<N> = match &self.badges.drag {
			_ if !self.badges.ready() => vec![hint(t::overlay_checking())],
			Some((_, order)) => order.iter().filter_map(|id| handlers.iter().find(|h| h.id == *id)).map(|h| self.handler_row(h)).collect(),
			None => handlers.iter().map(|h| self.handler_row(h)).collect(),
		};
		let buttons = row(vec![
			button(t::select_all(), |w: &mut Self| w.set_all(true)).enabled(self.can_select(true)),
			button(t::select_none(), |w: &mut Self| w.set_all(false)).enabled(self.can_select(false)).margin(8.0, 0.0, 0.0, 0.0),
		]);
		card(column(vec![words(t::overlay_custom_order_label(), t::overlay_custom_order_hint()), buttons.margin(0.0, 8.0, 0.0, 0.0), column(rows).margin(0.0, 8.0, 0.0, 0.0)]))
	}

	pub(super) fn overlays(&self) -> Vec<N> {
		const MODES: [OverlayMode; 2] = [OverlayMode::FollowSystem, OverlayMode::Custom];
		let mode = combo(MODES.map(t::overlay_mode_name), MODES.iter().position(|&m| m == self.settings.overlay_mode), |w: &mut Self, i| {
			w.change(|s| s.overlay_mode = MODES[i]);
			w.look_for_handlers();
		});
		let about = column(vec![text(t::overlay_order_label()), hint(t::overlay_follow_system_hint()), hint(t::overlay_custom_hint()).margin(0.0, 4.0, 0.0, 0.0)]);
		vec![
			page_title(Page::Overlays.name()),
			hint(t::overlays_page_hint()).margin(0.0, 2.0, 0.0, 16.0),
			card(beside(about, mode.named(t::overlay_order_label()).fixed(150.0))),
			if self.custom() {
				self.order_card()
			} else {
				switch(t::show_shortcut_arrows_label(), t::show_shortcut_arrows_hint(), self.settings.show_shortcut_arrows, |s, on| s.show_shortcut_arrows = on)
			},
			self.restore_row(),
		]
	}
}

#[cfg(test)]
mod tests {
	use super::*;
	use crate::badges::State as Loading;

	fn handler(id: &str, enabled: bool) -> OverlayHandler {
		OverlayHandler { id: id.into(), enabled, ..Default::default() }
	}

	fn installed(id: &str, priority: i32, state: Loading) -> Installed {
		Installed { id: id.into(), name: id.into(), priority, state }
	}

	#[test]
	fn empty_list_follows_the_system() {
		let all = [installed("{a}", 5, Loading::Loaded), installed("{b}", 0, Loading::Full), installed("{c}", 5, Loading::Nothing)];
		assert_eq!(arranged(&[], &all), [handler("{b}", true), handler("{a}", true), handler("{c}", false), handler(SYSTEM, true)]);
	}

	#[test]
	fn newcomers_go_before_the_system_ones() {
		let all = [installed("{A}", 0, Loading::Loaded), installed("{new}", 9, Loading::Loaded)];
		let list = [handler("{gone}", true), handler(SYSTEM, true), handler("{a}", false)];
		assert_eq!(arranged(&list, &all), [handler("{new}", true), handler(SYSTEM, true), handler("{a}", false)]);
		// 没有变化就原样。
		let list = arranged(&list, &all);
		assert_eq!(arranged(&list, &all), list);
	}

	#[test]
	fn dragging_moves_past_middles() {
		let order: Vec<String> = ["a", "b", "c", "d"].map(str::to_owned).into();
		let middles = [10.0, 30.0, 50.0, 90.0];
		let after = |id: &str, y: f32| dragged(&order, id, y, &middles).concat();
		assert_eq!(after("a", 12.0), "abcd");
		assert_eq!(after("a", 31.0), "bacd");
		assert_eq!(after("a", 99.0), "bcda");
		assert_eq!(after("d", 29.0), "adbc");
		assert_eq!(after("d", 0.0), "dabc");
		assert_eq!(after("b", 49.0), "abcd");
	}
}
