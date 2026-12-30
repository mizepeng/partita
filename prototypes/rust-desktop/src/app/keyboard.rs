//! 键盘：按键作用在哪些图标上，方向键和打字选中哪一个。
//!
//! 按键从两处来：本程序的窗口有焦点时直接收到；资源管理器的桌面在前台时由 [`crate::hook`] 拦下来。

use windows::Win32::UI::Input::KeyboardAndMouse::{KEYEVENTF_KEYUP, VK_CONTROL, VK_NONAME, VK_SHIFT, keybd_event};

use super::*;
use crate::desktop::host::{REDO, UNDO};
use crate::desktop::host::is_desktop;
use crate::keys::{self, Key, Toward, neighbor};

impl App {
	/// 现在按着哪些修饰键。隔离桌面上读不到键盘，由自动测试来定。
	pub(super) fn mods(&self) -> Mods {
		if self.isolated {
			return self.held;
		}
		let held = |key: u16| unsafe { GetKeyState(i32::from(key)) < 0 };
		Mods { control: held(VK_CONTROL.0), shift: held(VK_SHIFT.0), alt: held(VK_MENU.0) }
	}

	/// 按键归哪个分区管，空的是桌面。标签换掉或者删掉以后就归桌面。
	fn focused(&self) -> Option<(usize, usize)> {
		let (screen, fence, tab) = self.find_tab(self.focus?)?;
		(self.screens[screen].fences[fence].active == tab).then_some((screen, fence))
	}

	/// 按键管得到的图标，按排列的先后。
	pub(super) fn ordered(&self) -> Vec<At> {
		if let Some((screen, fence)) = self.focused() {
			return (0..self.screens[screen].fences[fence].items().len()).map(|index| At { screen, home: Home::Fence(fence), index }).collect();
		}
		self.loose_ordered()
	}

	/// 散放的图标，按排列的先后。
	pub(super) fn loose_ordered(&self) -> Vec<At> {
		let mut all: Vec<At> = self.places().into_iter().filter(|at| at.home == Home::Desktop && !self.screens[at.screen].loose.hidden()).collect();
		// 和资源管理器一样，一列一列从上往下。
		all.sort_by_key(|&at| {
			let cell = self.screens[at.screen].loose.icons()[at.index].cell;
			(at.screen, cell.x, cell.y)
		});
		all
	}

	/// 键盘从哪个图标算起：最近点过或者用键盘选中的那个，它没选中时是排在最前的选中的那个。
	pub(super) fn current(&self, all: &[At]) -> Option<usize> {
		let lead = all.iter().position(|&at| self.item(at).selected && self.lead.is_some() && self.item(at).path == self.lead);
		lead.or_else(|| all.iter().position(|&at| self.item(at).selected))
	}

	/// 本程序的窗口收到一个按键。
	pub(super) fn key_down(&mut self, code: u16) -> Result<()> {
		let mods = self.mods();
		if let Some(key) = keys::command(code, mods) {
			self.key(key, mods)
		} else {
			if let Some(letter) = keys::letter(code, mods) {
				self.type_ahead(letter);
			}
			Ok(())
		}
	}

	pub(super) fn key(&mut self, key: Key, mods: Mods) -> Result<()> {
		self.close_menus();
		self.name_click = None;
		match key {
			Key::Open => {
				let all = self.chosen_items();
				self.open_all(&all)?;
			}
			Key::SelectAll => {
				let all = self.ordered();
				self.select(None, false);
				all.iter().for_each(|&at| self.set_selected(at, true));
			}
			Key::Go(toward) => self.go(toward, mods.shift),
			Key::Refresh => match self.focused() {
				Some((screen, fence)) => {
					let number = self.screens[screen].fences[fence].tab().number;
					self.refresh_fence(number);
				}
				None => self.refresh_loose(),
			},
			Key::Escape => {
				if !self.cancel_drag()? && !self.escape_raise() {
					self.select(None, false);
				}
			}
			Key::Parent => {
				if let Some(number) = self.focus {
					self.navigate_up(number);
				}
			}
			Key::Filter => {
				if let Some(number) = self.focus {
					self.open_filter(number)?;
				}
			}
			Key::Menu => self.key_menu(),
			Key::Preview => self.toggle_preview(),
			Key::Properties => self.properties()?,
			Key::Delete => self.delete(false)?,
			Key::Erase => self.delete(true)?,
			Key::Rename => self.rename_first()?,
			Key::Copy => self.clip(false)?,
			Key::Cut => self.clip(true)?,
			Key::Paste => {
				let number = self.focused().map(|(screen, fence)| self.screens[screen].fences[fence].tab().number);
				self.paste(number)?;
			}
			// 分区里没有自己的撤销，和 WPF 版一样只管桌面。
			Key::Undo if self.focused().is_none() => self.tell_desktop(UNDO),
			Key::Redo if self.focused().is_none() => self.tell_desktop(REDO),
			Key::Undo | Key::Redo => {}
		}
		Ok(())
	}

	/// 整个桌面上选中的图标，包括分区里的。
	pub(super) fn chosen_items(&self) -> Vec<At> {
		self.places().into_iter().filter(|&at| self.item(at).selected).collect()
	}

	fn go(&mut self, toward: Toward, extend: bool) {
		let all = self.ordered();
		let (cells, spacing, page) = match self.focused() {
			Some((screen, fence)) => {
				let s = &self.screens[screen];
				let cells = &s.fences[fence].flow.cells;
				let spacing = cells.first().map_or(Point { x: 1, y: 1 }, |c| Point { x: c.width(), y: c.height() });
				(cells.iter().map(|c| Point { x: c.left, y: c.top }).collect::<Vec<_>>(), spacing, s.frame(fence).view().height())
			}
			None => {
				let spacing = self.desk.as_ref().and_then(|d| d.snapshot.as_ref()).map_or(Point { x: 1, y: 1 }, |s| s.spacing);
				(all.iter().map(|&at| self.screens[at.screen].loose.icons()[at.index].cell).collect(), spacing, 0)
			}
		};
		let to = match self.current(&all) {
			Some(from) => neighbor(&cells, from, toward, spacing, page),
			None if toward == Toward::End => all.len().checked_sub(1),
			None => (!all.is_empty()).then_some(0),
		};
		if let Some(to) = to {
			self.land_on(all[to], extend);
		}
	}

	/// 键盘选中这一个，滚到看得见。
	pub(super) fn land_on(&mut self, at: At, extend: bool) {
		match (extend, at.home) {
			(false, _) => self.select(Some(at), false),
			// 分区里从起点到这里的一段都选中，往回走会缩小。桌面上没有先后一说，只往上加。
			(true, Home::Fence(_)) => self.select_range(at),
			(true, Home::Desktop) => self.set_selected(at, true),
		}
		self.lead = self.item(at).path.clone();
		if !extend {
			self.anchor.clone_from(&self.lead);
		}
		self.reveal(at);
	}

	/// 打字选中名称以它开头的图标。
	pub(super) fn type_ahead(&mut self, letter: char) {
		let all = self.ordered();
		if all.is_empty() {
			return;
		}
		let current = self.current(&all);
		let names: Vec<String> = all.iter().map(|&at| self.item(at).name.clone()).collect();
		let names: Vec<&str> = names.iter().map(String::as_str).collect();
		if let Some(found) = self.typing.add(letter, now(), &names, current) {
			self.land_on(all[found], false);
		}
	}

	/// 菜单键：弹出选中图标的菜单，没有选中的就弹出分区的菜单。
	fn key_menu(&mut self) {
		let shut = self.focused().is_some_and(|(screen, fence)| self.screens[screen].fences[fence].collapsed);
		if shut {
			return;
		}
		let all = self.ordered();
		if let Some(at) = self.current(&all).map(|i| all[i]) {
			self.reveal(at);
			// 弹在看得见的那一部分的正中，图标比分区还大时也不会跑到外面。
			let (area, view) = (self.icon_area(at), self.view_area(at));
			let point = area.intersect(view).unwrap_or(view).middle();
			self.item_menu(at, point, false, now());
		} else if let Some((screen, fence)) = self.focused() {
			let whole = self.screens[screen].fences[fence].whole();
			let list = self.screens[screen].frame(fence).list().offset(whole.left, whole.top);
			let subject = self.inside(screen, fence);
			self.fence_menu(screen, fence, subject, Point { x: list.left, y: list.top }, false, now());
		}
	}

	/// 一个图标的格子的屏幕范围。
	pub(super) fn icon_area(&self, at: At) -> Rect {
		let s = &self.screens[at.screen];
		match at.home {
			Home::Desktop => s.loose.icons()[at.index].closed,
			Home::Fence(fence) => {
				let (f, whole) = (&s.fences[fence], s.fences[fence].whole());
				s.frame(fence).cell(&f.flow, f.tab().scroll, at.index).offset(whole.left, whole.top)
			}
		}
	}

	/// 图标在屏幕上哪一块范围里才看得见。
	fn view_area(&self, at: At) -> Rect {
		let s = &self.screens[at.screen];
		match at.home {
			Home::Desktop => s.work,
			Home::Fence(fence) => {
				let whole = s.fences[fence].whole();
				s.frame(fence).list().offset(whole.left, whole.top)
			}
		}
	}

	/// 按住 Shift 点一个图标：从起点到它，中间的都选中。起点不在同一处的就只加上它。
	pub(super) fn select_range(&mut self, to: At) {
		let all: Vec<At> = self.ordered();
		let start = all.iter().position(|&at| self.anchor.is_some() && self.item(at).path == self.anchor).or_else(|| self.current(&all));
		let (Some(from), Some(to)) = (start, all.iter().position(|&at| at == to)) else {
			return self.set_selected(to, true);
		};
		let range = from.min(to)..=from.max(to);
		for (i, at) in all.into_iter().enumerate() {
			self.set_selected(at, range.contains(&i));
		}
	}

	/// 在桌面空白处按下时，别的程序可能还在前台。桌面不在前台，之后的按键就到不了这里。
	pub(super) fn bring_desktop_forward(&self) {
		if self.isolated {
			return;
		}
		// 可能要试几次，不占界面线程。
		std::thread::spawn(|| unsafe {
			let desktop = GetShellWindow();
			for _ in 0..5 {
				if desktop.is_invalid() || is_desktop(GetForegroundWindow()) {
					return;
				}
				// 系统只让最近有输入的程序换前台，发一个没人用的键就算有过。
				keybd_event(VK_NONAME.0 as u8, 0, KEYEVENTF_KEYUP, 0);
				let _ = SetForegroundWindow(desktop);
				std::thread::sleep(Duration::from_millis(30));
			}
			log("点了桌面，但没能把它切到前台");
		});
	}
}
