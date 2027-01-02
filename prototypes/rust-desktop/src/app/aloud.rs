//! 桌面上的分区和图标给屏幕阅读器看的一份，和照它的要求操作。打了码的、锁着的不说出名称。

use std::hash::{DefaultHasher, Hash, Hasher};

use windows::Win32::Graphics::Gdi::ClientToScreen;

use super::*;
use crate::reader::{self, Ask, Do, Kind, Page, Part, State};
use crate::settings::FenceView;

/// 最多多久整理一次，秒。
const EVERY: f64 = 0.05;
/// 放过去焦点以后多久以内的操作算是一起的，秒。
const SAME: f64 = 0.5;

/// 说给哪个窗口听的，说的是哪一层。
#[derive(Clone, Copy)]
struct Stand {
	window: HWND,
	screen: usize,
	/// 盖住别的程序的那一层。
	front: bool,
}

/// 一个控件是哪样东西。
#[derive(Clone, Copy, Debug, PartialEq)]
enum Subject {
	None,
	Item(At),
	/// 哪个显示器、哪个分区、第几个标签。
	Tab(usize, usize, usize),
	Lock(usize, usize, usize),
	Button(usize, usize, Button),
	/// 哪个标签的图标，编号。
	List(usize),
	/// 锁着的内容。
	Cover(usize),
}

#[derive(Default)]
struct Book {
	page: Page,
	subjects: Vec<Subject>,
	origin: Point,
}

impl Book {
	/// 放进第 `parent` 个里面，`about` 用来算编号，返回自己是第几个。`part` 的范围是屏幕上的。
	fn add(&mut self, parent: usize, about: impl Hash, subject: Subject, part: Part) -> usize {
		let mut hasher = DefaultHasher::new();
		about.hash(&mut hasher);
		self.page.parts.push(Part { id: hasher.finish() | 1, parent, area: part.area.offset(-self.origin.x, -self.origin.y), ..part });
		self.subjects.push(subject);
		self.subjects.len() - 1
	}
}

const fn many(name: String, area: Rect) -> Part {
	Part { id: 0, parent: 0, kind: Kind::List, name, help: String::new(), area, disabled: false, focusable: true, away: false, live: false, state: State::Many }
}

impl App {
	/// 有哪些窗口要给屏幕阅读器看。
	///
	/// 焦点在接键盘的小窗口上，屏幕阅读器从它问起，所以它也说一份，说的是焦点在的那一层。
	fn stands(&self) -> Vec<Stand> {
		let all = self.ordered();
		let fence = |screen: usize, fence: usize| (screen, self.screens[screen].fences[fence].lifted);
		let chosen = self.current(&all).map(|i| match all[i] {
			At { screen, home: Home::Fence(at), .. } => fence(screen, at),
			At { screen, home: Home::Desktop, .. } => (screen, false),
		});
		let listed = || self.focus.and_then(|number| self.find_tab(number)).map(|(screen, at, _)| fence(screen, at));
		let here = || (self.screens.iter().position(|s| s.area.contains(focus::place())).unwrap_or(0), false);
		let (screen, front) = chosen.or_else(listed).unwrap_or_else(here);
		let layers = self.screens.iter().enumerate().flat_map(|(screen, s)| [(s.input, false), (s.windows()[3], true)].map(|(window, front)| Stand { window, screen, front }));
		layers.chain([Stand { window: focus::window(), screen, front }]).collect()
	}

	/// 一个窗口现在的样子。
	fn spell(&self, Stand { window, screen, front }: Stand) -> Book {
		let s = &self.screens[screen];
		let mut origin = POINT::default();
		let _ = unsafe { ClientToScreen(window, &mut origin) };
		let mut book = Book { origin: Point { x: origin.x, y: origin.y }, ..Default::default() };
		let title = if front { text::fence_window_title() } else { text::desktop_layer_title() };
		book.add(0, "", Subject::None, Part { name: title, area: s.area, ..Default::default() });
		book.page.parts[0].id = 0;
		if s.veiled() {
			return book;
		}
		if !front && !s.loose.hidden() {
			let list = book.add(0, "loose", Subject::None, many(text::settings::privacy_desktop_icons().to_owned(), s.work));
			for at in self.loose_ordered().into_iter().filter(|at| at.screen == screen) {
				self.spell_item(&mut book, list, at, s.work);
			}
		}
		for (fence, f) in s.fences.iter().enumerate().filter(|(_, f)| f.lifted == front && !f.away()) {
			self.spell_fence(&mut book, screen, fence, f);
		}
		let all = self.ordered();
		let subject = self.current(&all).map(|i| Subject::Item(all[i]));
		let place = |wanted: Subject| book.subjects.iter().position(|&s| s == wanted);
		let focus = subject.and_then(place).or_else(|| self.focus.and_then(|number| place(Subject::List(number))));
		book.page.focus = focus.map_or(0, |i| book.page.parts[i].id);
		book.page.active = if window == focus::window() {
			focus.is_some() && focus::held()
		} else {
			// 桌面在前台时按键由钩子拦下来，焦点不在本程序，但按键管的是这里的图标。
			!focus::held() && (self.isolated || focus.is_some() && crate::desktop::host::is_desktop(unsafe { GetForegroundWindow() }))
		};
		book
	}

	fn spell_item(&self, book: &mut Book, list: usize, at: At, view: Rect) {
		let item = self.item(at);
		if item.away {
			return;
		}
		let hidden = self.mask_at(at).names;
		let area = self.icon_area(at);
		let seen = area.intersect(view);
		let detailed = !hidden && matches!(at.home, Home::Fence(f) if self.screens[at.screen].fences[f].style().view == FenceView::Details);
		let help = if detailed { item.details().into_iter().filter(|d| !d.is_empty()).collect::<Vec<_>>().join("  ") } else { String::new() };
		let part = Part {
			kind: Kind::Item,
			name: if hidden { text::hidden_name().to_owned() } else { item.name.clone() },
			help,
			area: seen.unwrap_or(area),
			focusable: true,
			away: seen.is_none(),
			state: State::Chosen(item.selected),
			..Default::default()
		};
		// 没有文件的系统图标按名称认。
		let name = if item.path.is_none() { &*item.name } else { "" };
		book.add(list, (self.zone(at), &item.path, name), Subject::Item(at), part);
	}

	fn spell_fence(&self, book: &mut Book, screen: usize, fence: usize, f: &crate::screen::Fence) {
		let (frame, whole) = (self.screens[screen].frame(fence), f.whole());
		let on_screen = |area: Rect| area.offset(whole.left, whole.top);
		let title = |t: &Tab| if t.mask.blurred_title(f.bared).is_some() { text::hidden_name().to_owned() } else { t.group.title.clone() };
		let tab = f.tab();
		let number = tab.number;
		let group = book.add(0, ("fence", f.tabs.iter().map(|t| t.number).min()), Subject::None, Part { kind: Kind::Group, name: title(tab), area: f.visible(), ..Default::default() });
		if !frame.style.bare {
			if f.tabs.len() > 1 {
				let tabs = book.add(group, ("tabs", number), Subject::None, Part { kind: Kind::Tabs, area: on_screen(frame.bar()), ..Default::default() });
				for (i, (t, &strip)) in f.tabs.iter().zip(&f.strips).enumerate() {
					let part = Part { kind: Kind::Tab, name: title(t), area: on_screen(frame.tab_face(strip)), state: State::Chosen(i == f.active), ..Default::default() };
					book.add(tabs, ("tab", t.number), Subject::Tab(screen, fence, i), part);
				}
			}
			let press = |name: &str, area: Rect| Part { kind: Kind::Button, name: name.to_owned(), area: on_screen(area), state: State::Press, ..Default::default() };
			for (i, (t, area)) in f.tabs.iter().zip(&f.locks).enumerate() {
				if let Some(area) = area {
					book.add(group, ("lock", t.number), Subject::Lock(screen, fence, i), press(text::lock::lock_tip(t.sealed), *area));
				}
			}
			// 排好的次序是从右往左，念的时候从左往右。
			for (button, area) in frame.buttons().into_iter().rev() {
				book.add(group, ("button", number, button as u8), Subject::Button(screen, fence, button), press(Self::button_name(button, f.rolled_up), frame.button_face(area)));
			}
		}
		if f.collapsed {
			return;
		}
		if tab.sealed {
			let part = Part { kind: Kind::Button, name: text::lock::lock_tip(true).to_owned(), area: on_screen(frame.body()), state: State::Press, ..Default::default() };
			book.add(group, ("cover", number), Subject::Cover(number), part);
			return;
		}
		// 文件夹找不到时里面写着路径。
		if let Some(empty) = tab.empty_text().filter(|_| tab.mask.blurred_title(f.bared).is_none()) {
			book.add(group, ("empty", number), Subject::None, Part { kind: Kind::Text, name: empty, area: on_screen(frame.list()), ..Default::default() });
		}
		let view = on_screen(frame.list());
		let list = book.add(group, ("list", number), Subject::List(number), many(title(tab), view));
		for index in 0..f.items().len() {
			self.spell_item(book, list, At { screen, home: Home::Fence(fence), index }, view);
		}
	}

	/// 有人来问过的窗口，变了就告诉系统。返回下次整理的时刻。
	pub(super) fn tend_reader(&mut self) -> Option<f64> {
		let stands: Vec<Stand> = if reader::is_used() { self.stands().into_iter().filter(|s| reader::is_read(s.window)).collect() } else { Vec::new() };
		if stands.is_empty() {
			return None;
		}
		let at = now();
		if at < self.read_at + EVERY {
			return Some(self.read_at + EVERY);
		}
		self.read_at = at;
		for stand in stands {
			reader::publish(stand.window, self.spell(stand).page);
		}
		None
	}

	/// 照屏幕阅读器的要求做。
	pub(super) fn obey(&mut self, window: HWND, ask: &Ask) -> Result<()> {
		let Some(stand) = self.stands().into_iter().find(|s| s.window == window) else {
			return Ok(());
		};
		let book = self.spell(stand);
		let Some(subject) = book.page.parts.iter().position(|p| p.id == ask.id).map(|i| book.subjects[i]) else {
			return Ok(());
		};
		match (subject, &ask.what) {
			(Subject::Item(at), Do::Press) => {
				self.focus = self.zone(at);
				self.land_on(at, false);
				self.open_all(&[at])?;
			}
			(Subject::Item(at), Do::Focus | Do::Select) => {
				self.focused_by_reader = Some((now(), ask.id, self.chosen_items()));
				self.focus = self.zone(at);
				self.land_on(at, false);
			}
			(Subject::Item(at), Do::Choose(on)) => {
				// 系统在每次操作以前都会先把焦点放过去，这里放过去就是只选中它。原来选着的要接着算。
				if let Some((when, id, chosen)) = self.focused_by_reader.take()
					&& id == ask.id && now() < when + SAME
				{
					for at in self.places() {
						self.set_selected(at, chosen.contains(&at));
					}
				}
				self.set_selected(at, *on);
			}
			(Subject::Item(at), Do::Reveal) => self.reveal(at),
			(Subject::List(number), Do::Focus) => self.focus = Some(number),
			(Subject::Tab(screen, fence, tab), Do::Press | Do::Select) => {
				self.switch_tab(screen, fence, tab);
				self.keep_layout();
			}
			(Subject::Lock(screen, fence, tab), Do::Press) => self.press_lock(screen, fence, tab),
			(Subject::Cover(number), Do::Press) => self.unlock(number),
			(Subject::Button(screen, fence, button), Do::Press) => {
				let tab = self.screens[screen].fences[fence].tab();
				let (number, filtering) = (tab.number, tab.typed.is_some());
				match button {
					Button::Roll => self.toggle(screen, fence),
					Button::Menu => self.button_menu(screen, fence),
					Button::Filter => self.toggle_filter(number, filtering)?,
					Button::Back => self.navigate_up(number),
				}
			}
			_ => {}
		}
		// 做完马上整理，等着的那一边看到的就是新的。
		self.read_at = 0.0;
		self.tend_reader();
		Ok(())
	}
}
