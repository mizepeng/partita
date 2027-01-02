//! 把界面整理成给屏幕阅读器的一份，和照它的要求操作。

use std::sync::Arc;

use windows::Win32::UI::Input::KeyboardAndMouse::GetFocus;

use super::super::{Face, Range};
use super::*;
use crate::reader::{Ask, Do, Kind, Page, Part, State};

/// 里面第几项的编号，展开的下拉列表和自己画的一块都这样算。
fn option(id: u64, index: u64) -> u64 {
	(id ^ 0x5D0B_1A6C_93E4_7F28).wrapping_add((index + 1).wrapping_mul(0x9E37_79B9_7F4A_7C15))
}

/// 自己画的一块里，第几个列表的第几项。列表自己是第 0 项。
fn line(id: u64, list: usize, index: usize) -> u64 {
	option(id, ((list as u64 + 1) << 32) + index as u64)
}

/// 没有写明的一串，自动归成的列表的编号，从第一项的来。
fn list(id: u64) -> u64 {
	!id
}

impl<T: App> Host<T> {
	/// 现在的样子。
	pub(super) fn spell(&mut self) -> Page {
		self.settle();
		self.unsaid.set(false);
		let scale = self.canvas.scale();
		let px = |v: f32| (v * scale).round() as i32;
		let place = |a: Area| Rect { left: px(a.x), top: px(a.y), right: px(a.right()), bottom: px(a.bottom()) };
		let mut parts = vec![Part { area: place(Area::new(0.0, 0.0, self.size.0, self.size.1)), ..Default::default() }];
		// 正在往里放的列表，和刚放进去的一项。
		let (mut run, mut last): (Option<usize>, Option<usize>) = (None, None);
		let mut focus = self.at.focus;
		// 焦点不在哪个控件上时，按键归自己画的一块，算在它里面。
		let mut spoken = 0;
		for item in self.layout.items.iter().filter(|i| !i.covered) {
			let tip = item.tip.clone().unwrap_or_default();
			let away = item.visible().is_empty();
			let mut part = Part {
				id: item.id,
				name: if item.name.is_empty() { tip.clone() } else { item.name.clone() },
				area: place(if away { item.area } else { item.visible() }),
				disabled: !item.enabled,
				focusable: item.focusable(),
				away,
				live: item.live,
				..Default::default()
			};
			if part.name != tip {
				part.help = tip;
			}
			(part.kind, part.state) = match (&item.role, &item.shape) {
				(Role::Press(_), _) => match item.sort {
					Sort::Check(on) => (Kind::Check, State::On(on)),
					Sort::Radio(on) => (Kind::Radio, State::Chosen(on)),
					Sort::Item(on) => (Kind::Item, State::Chosen(on)),
					Sort::Tab(on) => (Kind::Tab, State::Chosen(on)),
					Sort::Link => (Kind::Link, State::Press),
					Sort::Plain | Sort::Button => (Kind::Button, State::Press),
				},
				(Role::Choose { items, chosen, .. }, _) => {
					let open = self.open.as_ref().is_some_and(|o| o.id == item.id);
					(Kind::Combo, State::Fold { open, text: chosen.and_then(|c| items.get(c)).map(|i| i.text.clone()).unwrap_or_default() })
				}
				(Role::Slide { range: Range { from, to, step }, value, .. }, _) => (Kind::Slider, State::Range { value: *value, from: *from, to: *to, step: *step }),
				(role @ (Role::Write { .. } | Role::Keys { .. }), Shape::Edit(field)) => {
					let editing = self.editing.as_ref().filter(|e| e.id == item.id);
					let text: Arc<[u16]> = editing.map_or_else(|| field.text.encode_utf16().collect(), |e| e.editor.text().encode_utf16().collect());
					if part.help.is_empty() && text.is_empty() {
						part.help.clone_from(&field.hint);
					}
					(Kind::Edit, State::Words { text, selected: editing.map_or((0, 0), |e| e.editor.selection()), fixed: field.fixed || matches!(role, Role::Keys { .. }), secret: field.secret })
				}
				(_, Shape::List) => (Kind::List, State::None),
				(_, Shape::Progress(done)) => (Kind::Progress, State::Done(done.map(f64::from))),
				(_, Shape::Text(words)) if item.owner == 0 && words.face != Face::Symbol && !words.text.trim().is_empty() => {
					part.name.clone_from(&words.text);
					(Kind::Text, State::None)
				}
				(Role::Touch(_), _) => {
					let aloud = item.voice.map(|v| (v.say)(&self.app)).unwrap_or_default();
					for (l, list) in aloud.lists.into_iter().enumerate() {
						let into = parts.len();
						parts.push(Part { id: line(item.id, l, 0), kind: Kind::List, name: list.name, area: place(list.area), ..Default::default() });
						for (i, one) in list.lines.into_iter().enumerate() {
							let seen = one.area.intersect(list.area);
							let id = line(item.id, l, i + 1);
							if list.main && one.chosen {
								spoken = id;
							}
							let area = place(if seen.is_empty() { one.area } else { seen });
							parts.push(Part { id, parent: into, kind: Kind::Item, name: one.name, help: one.help, area, focusable: true, away: seen.is_empty(), state: State::Chosen(one.chosen), ..Default::default() });
						}
					}
					(run, last) = (None, None);
					match aloud.words {
						Some(text) => {
							spoken = item.id;
							(Kind::Document, State::Words { text, selected: (0, 0), fixed: true, secret: false })
						}
						// 有名字的是一张图。
						None if spoken == 0 && !part.name.is_empty() => (Kind::Picture, State::None),
						None => continue,
					}
				}
				_ => continue,
			};
			// 一段链接折成几行时有几块。
			if let Some(same) = parts.iter_mut().find(|p| p.id == part.id) {
				same.area = same.area.union(part.area);
				continue;
			}
			let at = parts.len();
			match part.kind {
				Kind::List => run = Some(at),
				Kind::Item | Kind::Tab => {
					let (inside, outside) = if part.kind == Kind::Item { (Kind::Item, Kind::List) } else { (Kind::Tab, Kind::Tabs) };
					let fits = |&r: &usize| parts[r].kind == outside && parts.iter().skip(r + 1).filter(|p| p.parent == r).all(|p| p.kind == inside);
					let into = run.filter(fits).unwrap_or(at);
					if into == at {
						parts.push(Part { id: list(part.id), kind: outside, area: part.area, ..Default::default() });
					}
					run = Some(into);
					parts[into].area = parts[into].area.union(part.area);
					part.parent = into;
					last = Some(parts.len());
				}
				// 一项里面的按钮归它，不把列表断开。
				_ if last.is_some_and(|l| run.is_some() && encloses(parts[l].area, part.area)) => part.parent = last.expect("刚看过有"),
				_ => (run, last) = (None, None),
			}
			parts.push(part);
			if let Role::Choose { items, .. } = &item.role
				&& let Some(open) = self.open.as_ref().filter(|o| o.id == item.id)
			{
				let combo = parts.len() - 1;
				for (i, one) in items.iter().enumerate() {
					let area = Area::new(open.area.x, open.area.y + LIST_EDGE + i as f32 * ROW - open.offset, open.area.width, ROW);
					let seen = area.intersect(open.area);
					let away = seen.is_empty();
					parts.push(Part {
						id: option(item.id, i as u64),
						parent: combo,
						kind: Kind::Item,
						name: one.text.clone(),
						area: place(if away { area } else { seen }),
						disabled: one.disabled,
						focusable: true,
						away,
						state: State::Chosen(open.at == Some(i)),
						..Default::default()
					});
				}
				if let Some(at) = open.at {
					focus = option(item.id, at as u64);
				}
			}
		}
		// 0 是哪个控件都没有焦点，窗口自己的编号也是 0。
		if focus == 0 || !parts.iter().any(|p| p.id == focus) {
			focus = spoken;
		}
		// 隔离桌面上没有前台窗口，当作在前台，检查里才看得到焦点。
		let active = unsafe { GetFocus() } == self.window || !crate::desktop::host::on_real_desktop();
		Page { parts, focus, active }
	}

	/// 照屏幕阅读器的要求做。
	pub(super) fn obey(&mut self, Ask { id, what, .. }: &Ask) {
		self.settle();
		let id = *id;
		if let Some(open) = &mut self.open {
			let count = self.layout.items.iter().find_map(|i| if let (true, Role::Choose { items, .. }) = (i.id == open.id, &i.role) { Some(items.len()) } else { None });
			if let Some(at) = (0..count.unwrap_or(0)).find(|&i| option(open.id, i as u64) == id) {
				open.at = Some(at);
				open.show(count.unwrap_or(0));
				match what {
					Do::Press | Do::Select => self.choose_open(),
					_ => self.redraw(),
				}
				return;
			}
		}
		let voices: Vec<_> = self.layout.items.iter().filter_map(|i| i.voice.filter(|_| !i.covered).map(|v| (i.id, v))).collect();
		for (owner, voice) in voices {
			let found = (voice.say)(&self.app).lists.iter().enumerate().find_map(|(l, list)| (1..=list.lines.len()).find(|&i| line(owner, l, i) == id).map(|i| (l, i - 1)));
			if let Some(at) = found {
				(voice.pick)(&mut self.app, at, *what == Do::Press);
				return self.changed();
			}
		}
		let Some(item) = self.index(id).map(|i| &self.layout.items[i]) else {
			// 只有文字的也能滚过去。
			if let (Do::Reveal, Some(item)) = (what, self.layout.items.iter().find(|i| i.id == id)) {
				self.bring(item.area, item.clip);
			}
			return;
		};
		let (role, focusable, area, clip) = (item.role.clone(), item.focusable(), item.area, item.clip);
		if !item.enabled && *what != Do::Reveal {
			return;
		}
		match what {
			Do::Reveal => self.bring(area, clip),
			Do::Focus if focusable => self.focus(id, true),
			// 焦点不过去的一列，比如设置窗口搜到的结果，选中只是选着它，按了才算。
			Do::Select if matches!(item.sort, Sort::Item(_)) && !focusable => {
				let name = item.name.clone();
				if self.app.selected(&name) {
					self.changed();
				}
			}
			Do::Press | Do::Select => {
				if focusable {
					self.focus(id, false);
				}
				self.activate(id);
			}
			Do::Fold(open) if matches!(role, Role::Choose { .. }) => {
				if *open != self.open.as_ref().is_some_and(|o| o.id == id) {
					self.close_list();
					if *open {
						self.focus(id, true);
						self.activate(id);
					}
				}
			}
			Do::Slide(value) => {
				if let Role::Slide { range, act, .. } = role {
					act(&mut self.app, (stepped(&range, *value), true));
					self.changed();
				}
			}
			Do::Write(text) if focusable => {
				self.focus(id, false);
				if self.writable()
					&& let Some(editing) = &mut self.editing
				{
					editing.editor.select_all();
					if text.is_empty() {
						editing.editor.erase(Go::Left);
					} else {
						editing.editor.insert(text, false);
					}
					self.wrote();
				}
			}
			Do::Mark(from, to) => {
				if let Some(editing) = self.editing.as_mut().filter(|e| e.id == id) {
					editing.editor.put(*from, false);
					editing.editor.put(*to, true);
					self.caret_moved();
				}
			}
			_ => {}
		}
	}
}

fn encloses(outer: Rect, inner: Rect) -> bool {
	inner.left >= outer.left && inner.top >= outer.top && inner.right <= outer.right && inner.bottom <= outer.bottom
}
