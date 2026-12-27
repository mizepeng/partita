//! 分区菜单和图标菜单里属于本程序的条目：怎么排、现在勾着哪个、选中以后做什么。结构与 WPF 版 `FenceWindow.FenceMenuItems` 一致。

use super::fences::{Fresh, TEMPLATES};
use super::*;
use crate::entries::{Entry, What};
use crate::frame::reveal;
use crate::jobs::Menu;
use crate::menu::{Choice, Request, Subject};
use crate::settings::{FenceSettings, FenceView, IconSizeMode, RollEdge, SortField};
use crate::sorting::order_key;
use crate::text;
use crate::transfer::Action;

/// 菜单里的一条命令。分区按标签的编号来指，菜单开着的时候分区的次序可能会变。
#[derive(Clone, Debug, PartialEq)]
pub(super) enum Command {
	/// 新建分区。放在第几个显示器上，指定了位置就放在那里。
	New(Fresh, usize, Option<Rect>),
	Refresh(usize),
	Set(usize, Change),
	/// 单独改过的外观都改回跟随全局设置。
	FollowGlobal(usize),
	Rename(usize),
	/// 挪到第几个标签。
	MoveTab(usize, usize),
	Detach(usize),
	Roll(usize),
	OpenFolder(usize),
	CopyPath(usize),
	ChangeFolder(usize),
	Delete(usize),
	/// 从这个分区移到桌面上。桌面分区的只改归属，映射分区的真的移动文件。
	MoveOut(usize, Vec<PathBuf>),
	Pin(usize, Vec<String>, bool),
}

/// 改分区的哪一项设置。
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Change {
	Sort(SortField, bool),
	View(FenceView, Option<IconSizeMode>),
	Names(Option<bool>),
	/// 空的是自动。
	Roll(Option<RollEdge>),
	AutoHide(Option<bool>),
	TitleBar(Option<bool>),
	Lock(bool),
}

/// 正在排的一个菜单，条目的编号就是命令的次序。
#[derive(Default)]
struct Offer(Vec<Command>);

impl Offer {
	fn item(&mut self, text: impl Into<String>, command: Command) -> Entry {
		self.0.push(command);
		Entry { text: text.into(), kind: What::Choice(self.0.len() as u32 - 1), ..Default::default() }
	}

	/// 几项里选一项，`on` 是现在就是它。
	fn radio(&mut self, text: impl Into<String>, on: bool, command: Command) -> Entry {
		Entry { radio: true, checked: on, ..self.item(text, command) }
	}

	/// 跟随全局或者单独设成 `choices` 里的一项。
	fn overriding<const N: usize>(&mut self, now: Option<bool>, choices: [(&str, bool); N], global: &str, command: impl Fn(Option<bool>) -> Command) -> Vec<Entry> {
		let mut entries: Vec<Entry> = choices.into_iter().map(|(text, value)| self.radio(text, now == Some(value), command(Some(value)))).collect();
		entries.push(Entry::default());
		entries.push(self.radio(global, now.is_none(), command(None)));
		entries
	}
}

fn open(text: impl Into<String>, inner: Vec<Entry>) -> Entry {
	Entry { text: text.into(), kind: What::Open(inner), ..Default::default() }
}

/// `enabled` 为假时这一条是灰的。
fn when(enabled: bool, entry: Entry) -> Entry {
	Entry { disabled: !enabled, ..entry }
}

const SIZES: [IconSizeMode; 4] = [IconSizeMode::Small, IconSizeMode::Medium, IconSizeMode::Large, IconSizeMode::ExtraLarge];
const SORTS: [SortField; 5] = [SortField::Name, SortField::Type, SortField::Size, SortField::Modified, SortField::Custom];
const EDGES: [RollEdge; 4] = [RollEdge::Top, RollEdge::Bottom, RollEdge::Left, RollEdge::Right];

/// 单独改过、没有跟随全局的设置叫什么。
fn customized(fence: &FenceSettings) -> Vec<&'static str> {
	let names = [
		(fence.color.is_some(), text::menu_background_color()),
		(fence.opacity.is_some(), text::menu_opacity()),
		(fence.effect().is_some(), text::menu_background_effect()),
		(fence.border.is_some(), text::menu_border()),
		(fence.icon_size.is_some(), text::menu_icon_size()),
		(fence.show_icon_names.is_some(), text::menu_icon_names()),
		(fence.show_title_bar.is_some(), text::menu_title_bar()),
		(fence.auto_hide.is_some(), text::menu_auto_hide()),
	];
	names.into_iter().filter(|n| n.0).map(|n| n.1).collect()
}

impl App {
	/// 一个标签在配置里的设置。演示内容没有。
	pub(super) fn settings_of(&self, number: usize) -> Option<&FenceSettings> {
		let (screen, fence, tab) = self.find_tab(number)?;
		self.desk.as_ref()?.settings.fence(&self.screens[screen].fences[fence].tabs[tab].group.id)
	}

	/// 分区菜单的条目，作用于当前标签。
	fn fence_entries(&self, screen: usize, fence: usize) -> Option<(Vec<Entry>, Vec<Command>)> {
		let f = &self.screens[screen].fences[fence];
		let number = f.tab().number;
		let (all, own) = (&self.desk.as_ref()?.settings, self.settings_of(number)?);
		let (line, there) = (Entry::default, !f.tab().missing);
		let set = |change: Change| Command::Set(number, change);
		let mut offer = Offer::default();
		let o = &mut offer;
		let smart = TEMPLATES.iter().enumerate().map(|(i, t)| o.item((t.title)(), Command::New(Fresh::Smart(i), screen, None))).collect();
		let mut entries = vec![open(
			text::menu_new(),
			vec![
				o.item(text::menu_new_fence(), Command::New(Fresh::Empty, screen, None)),
				o.item(text::menu_new_portal_fence(), Command::New(Fresh::Folder, screen, None)),
				open(text::menu_new_smart_fence(), smart),
			],
		)];
		entries.extend([line(), o.item(text::menu_refresh(), Command::Refresh(number)), line()]);

		let (by, down) = (own.sort_by, own.sort_descending);
		let mut sort: Vec<Entry> = SORTS.into_iter().map(|field| o.radio(text::sort_field_name(field), !own.free_layout && by == field, set(Change::Sort(field, down)))).collect();
		let ordered = by != SortField::Custom && !own.free_layout;
		sort.push(line());
		sort.push(when(ordered, o.radio(text::menu_ascending(), !down, set(Change::Sort(by, false)))));
		sort.push(when(ordered, o.radio(text::menu_descending(), down, set(Change::Sort(by, true)))));
		entries.push(open(text::menu_sort_by(), sort));

		let size = own.icon_size.unwrap_or(all.default_icon_size);
		let mut view: Vec<Entry> =
			SIZES.into_iter().map(|s| o.radio(text::icon_size_name(s), own.view == FenceView::Icons && size == s, set(Change::View(FenceView::Icons, Some(s))))).collect();
		view.push(o.radio(text::menu_list(), own.view == FenceView::List, set(Change::View(FenceView::List, own.icon_size))));
		view.push(o.radio(text::menu_details(), own.view == FenceView::Details, set(Change::View(FenceView::Details, own.icon_size))));
		view.push(line());
		view.push(Entry { checked: own.icon_size.is_none(), ..o.item(text::menu_icon_size_global(), set(Change::View(own.view, None))) });
		entries.push(open(text::menu_view(), view));

		// 颜色、不透明度、背景效果和边框在画面支持以后再放进来。
		let names = o.overriding(own.show_icon_names, [(text::menu_show(), true), (text::menu_hide(), false)], text::menu_follow_global(), |v| set(Change::Names(v)));
		entries.extend([open(text::menu_appearance(), vec![open(text::menu_icon_names(), names)]), line(), o.item(text::menu_rename_fence(), Command::Rename(number))]);

		if f.tabs.len() > 1 {
			let (at, last, vertical) = (f.active, f.tabs.len() - 1, self.screens[screen].frame(fence).vertical());
			entries.push(open(
				text::menu_tabs(),
				vec![
					when(!own.locked && at > 0, o.item(text::menu_move_tab(false, vertical), Command::MoveTab(number, at.saturating_sub(1)))),
					when(!own.locked && at < last, o.item(text::menu_move_tab(true, vertical), Command::MoveTab(number, at + 1))),
					line(),
					when(!own.locked, o.item(text::menu_detach_tab(), Command::Detach(number))),
				],
			));
		}
		entries.push(o.item(if own.rolled_up { text::menu_roll_down() } else { text::menu_roll_up() }, Command::Roll(number)));
		let mut edges = vec![o.radio(text::menu_roll_auto(), own.roll_direction.is_none(), set(Change::Roll(None))), line()];
		edges.extend(EDGES.into_iter().map(|e| o.radio(text::roll_edge_name(e), own.roll_direction == Some(e), set(Change::Roll(Some(e))))));
		// 不显示标题栏的分区卷起后总是藏起来，这一项不起作用。
		let titled = own.show_title_bar.unwrap_or(all.show_title_bars);
		let hide = o.overriding(own.auto_hide, [(text::menu_on(), true), (text::menu_off(), false)], text::menu_follow_global_state(all.auto_hide), |v| set(Change::AutoHide(v)));
		let bar = o.overriding(own.show_title_bar, [(text::menu_show(), true), (text::menu_title_bar_hidden(), false)], text::menu_follow_global_shown(all.show_title_bars), |v| {
			set(Change::TitleBar(v))
		});
		entries.push(open(
			text::menu_roll_and_title(),
			vec![
				open(text::menu_roll_direction(), edges),
				when(titled, open(if titled { text::menu_auto_hide() } else { text::menu_auto_hide_unavailable() }, hide)),
				open(text::menu_title_bar(), bar),
			],
		));
		entries.push(open(text::menu_lock(), vec![Entry { checked: own.locked, ..o.item(text::menu_lock_position(), set(Change::Lock(!own.locked))) }]));
		if own.is_portal {
			let mut folder = vec![when(there, o.item(text::menu_open_folder(), Command::OpenFolder(number))), o.item(text::menu_copy_path(), Command::CopyPath(number))];
			if own.smart.is_none() {
				folder.push(o.item(text::menu_change_folder(), Command::ChangeFolder(number)));
			}
			entries.push(open(text::menu_folder(), folder));
		}
		let count = customized(own).len();
		entries.extend([
			line(),
			when(count > 0, o.item(text::menu_follow_global_all(count), Command::FollowGlobal(number))),
			o.item(text::menu_delete_fence(), Command::Delete(number)),
		]);
		Some((entries, offer.0))
	}

	/// 图标菜单里加的条目。`at` 是点中的图标，`paths` 是一起带上的全部。
	fn item_entries(&self, at: At, paths: &[PathBuf]) -> (Vec<Entry>, Vec<Command>) {
		let mut offer = Offer::default();
		let Home::Fence(fence) = at.home else {
			return Default::default();
		};
		let tab = self.screens[at.screen].fences[fence].tab();
		let Some(own) = self.settings_of(tab.number) else {
			return Default::default();
		};
		let out = if own.is_portal { text::menu_move_to_desktop() } else { text::menu_move_out() };
		let mut entries = vec![offer.item(out, Command::MoveOut(tab.number, paths.to_vec()))];
		// 自由摆放时位置由格子决定，没有置顶。
		let keys: Vec<String> = tab.group.items.iter().filter(|i| i.selected).map(|i| order_key(i, !own.is_portal)).collect();
		if !keys.is_empty() && !own.free_layout && tab.root.is_none() {
			let pinned = keys.iter().all(|k| own.pinned.iter().any(|p| text::same(p, k)));
			entries.push(offer.item(if pinned { text::menu_unpin() } else { text::menu_pin() }, Command::Pin(tab.number, keys, !pinned)));
		}
		(entries, offer.0)
	}

	/// 弹出右键菜单。点的图标没有选中时先只选它。
	pub(super) fn context_menu(&mut self, window: HWND, point: Point, extended: bool) {
		let started = now();
		self.leave_field();
		self.close_menus();
		if let Some(target) = self.item_under(window, point) {
			if !self.item(target).selected {
				self.select(Some(target), false);
			}
			let paths = self.gather(target);
			if !paths.is_empty() {
				let offer = self.item_entries(target, &paths);
				self.show_menu(Subject::Items(paths), offer, point, extended, started);
			}
			return;
		}
		let Some((screen, hit)) = self.hit(window, point) else {
			return;
		};
		let Some(fence) = hit.fence() else {
			return;
		};
		if let Some(tab) = self.tab_under(screen, fence, point).filter(|_| matches!(hit, Hit::Title(_))) {
			self.switch_tab(screen, fence, tab);
			self.keep_layout();
		}
		if let Some(offer) = self.fence_entries(screen, fence) {
			let subject = self.subject_at(window, point);
			self.show_menu(subject, offer, point, extended, started);
		}
	}

	/// 标题栏上的菜单按钮，菜单弹在它的左下角。
	pub(super) fn button_menu(&mut self, screen: usize, fence: usize) {
		let s = &self.screens[screen];
		let (whole, frame) = (s.fences[fence].whole(), s.frame(fence));
		let area = frame.buttons().into_iter().find(|b| b.0 == Button::Menu).map_or_else(Rect::default, |b| frame.button_face(b.1)).offset(whole.left, whole.top);
		if let Some(offer) = self.fence_entries(screen, fence) {
			self.show_menu(Subject::Own, offer, Point { x: area.left, y: area.bottom }, false, now());
		}
	}

	/// 在这里点右键，系统菜单是关于什么的。
	pub(super) fn subject_at(&self, window: HWND, point: Point) -> Subject {
		if let Some(target) = self.item_under(window, point) {
			return self.subject_of(target);
		}
		match self.hit(window, point) {
			// 文件夹不在了就没有它的背景菜单。
			Some((screen, Hit::Body(fence))) => {
				let tab = self.screens[screen].fences[fence].tab();
				tab.group.folder.clone().filter(|_| !tab.missing).map_or(Subject::Own, Subject::Inside)
			}
			_ => Subject::Own,
		}
	}

	fn show_menu(&mut self, subject: Subject, (entries, commands): (Vec<Entry>, Vec<Command>), point: Point, extended: bool, started: f64) {
		/// 菜单关掉以后，选中的编号可能晚一点才到，前几个菜单的命令还留着。
		const KEEP: usize = 4;
		let probe = std::mem::take(&mut self.probe).to_owned();
		self.prepare_menu(subject.clone(), true);
		if let Some(menu) = self.ready_menu.take() {
			self.menus += 1;
			self.popped = Some(menu.number);
			self.offered.push_back((menu.number, commands));
			if self.offered.len() > KEEP {
				self.offered.pop_front();
			}
			menu.show(Request { point, extended, started, probe, entries, subject });
			self.open_menus.push(menu);
			// 接着准备下一个，连着点也不用等。
			(self.prepare_at, self.prepared, self.moved) = (Some(started + AFTER_SHOW), false, started);
		}
	}

	/// 菜单进程说用户选了什么，或者菜单已经关了。
	pub(super) fn chosen(&mut self, menu: u64, choice: Choice) -> Result<()> {
		match choice {
			Choice::Closed => {
				self.popped.take_if(|p| *p == menu);
				Ok(())
			}
			Choice::Own(index) => {
				let command = self.offered.iter().find(|o| o.0 == menu).and_then(|o| o.1.get(index as usize)).cloned();
				command.map_or(Ok(()), |c| self.run(c))
			}
			// 图标改名在后面的阶段接上。
			Choice::Rename => Ok(()),
		}
	}

	pub(super) fn close_menus(&self) {
		self.open_menus.iter().for_each(Menu::close);
	}

	pub(super) fn run(&mut self, command: Command) -> Result<()> {
		match command {
			Command::New(fresh, screen, at) => return self.new_fence(fresh, screen, at),
			Command::Refresh(number) => self.refresh_fence(number),
			Command::Set(number, change) => self.set(number, change),
			Command::FollowGlobal(number) => return self.follow_global(number),
			Command::Rename(number) => return self.edit_title(number),
			Command::MoveTab(number, to) => self.move_tab(number, to),
			Command::Detach(number) => return self.detach_tab(number),
			Command::Roll(number) => {
				if let Some((screen, fence, _)) = self.find_tab(number) {
					self.toggle(screen, fence);
				}
			}
			Command::OpenFolder(number) => {
				let folder = self.find_tab(number).and_then(|(s, f, t)| self.screens[s].fences[f].tabs[t].group.folder.clone());
				self.opened += usize::from(folder.is_some());
				// 自动测试不打开任何东西。
				if let Some(folder) = folder.filter(|_| !self.isolated)
					&& let Err(error) = helper::open(&folder)
				{
					log(format_args!("打开文件夹失败：{error}"));
				}
			}
			Command::CopyPath(number) => {
				let folder = self.find_tab(number).and_then(|(s, f, t)| self.screens[s].fences[f].tabs[t].group.folder.clone());
				// 剪贴板是和真实桌面共用的，自动测试不碰。
				if let Some(folder) = folder.filter(|_| !self.isolated)
					&& let Err(error) = window::copy_text(&folder)
				{
					log(format_args!("复制文件夹路径失败：{error}"));
				}
			}
			Command::ChangeFolder(number) => return self.change_folder(number),
			Command::Delete(number) => return self.delete_fence(number),
			Command::MoveOut(number, paths) => {
				if self.settings_of(number).is_some_and(|s| s.is_portal) {
					if let (Some(desk), Some(watcher)) = (&self.desk, &self.watcher) {
						jobs::transfer(Action::Move, desk.folders[0].clone(), paths, watcher.reporter.clone());
					}
				} else {
					let keys: Vec<String> = paths.iter().map(|p| p.to_string_lossy().into_owned()).collect();
					self.assign(None, &keys, None);
				}
			}
			Command::Pin(number, keys, on) => {
				self.change_settings(number, false, |own| {
					own.pinned.retain(|p| !keys.iter().any(|k| text::same(k, p)));
					if on {
						own.pinned.extend(keys.iter().cloned());
					}
				});
				self.sort_again(number);
			}
		}
		Ok(())
	}

	/// 改一个分区的设置并保存，`together` 是同组的标签一起改。
	pub(super) fn change_settings(&mut self, number: usize, together: bool, edit: impl Fn(&mut FenceSettings)) {
		let Some((screen, fence, tab)) = self.find_tab(number) else {
			return;
		};
		let f = &self.screens[screen].fences[fence];
		let ids: Vec<&String> = f.tabs.iter().enumerate().filter(|(i, _)| together || *i == tab).map(|(_, t)| &t.group.id).collect();
		if let Some(desk) = &mut self.desk {
			desk.settings.fences.iter_mut().filter(|s| ids.contains(&&s.id)).for_each(edit);
			desk.save_soon();
		}
	}

	fn set(&mut self, number: usize, change: Change) {
		let Some((screen, fence, tab)) = self.find_tab(number) else {
			return;
		};
		match change {
			Change::Sort(field, descending) => {
				let t = &self.screens[screen].fences[fence].tabs[tab];
				let shown: Vec<String> = t.ordered().into_iter().map(|i| order_key(i, t.group.desktop)).collect();
				let own_order = t.root.is_none();
				self.change_settings(number, false, |own| {
					// 换成自定义时从现在看到的顺序开始。
					if field == SortField::Custom && own.sort_by != field && own_order {
						own.custom_order.clone_from(&shown);
					}
					(own.sort_by, own.sort_descending, own.free_layout) = (field, descending, false);
				});
			}
			Change::View(view, size) => self.change_settings(number, false, |own| (own.view, own.icon_size) = (view, size)),
			Change::Names(shown) => self.change_settings(number, false, |own| own.show_icon_names = shown),
			Change::Roll(direction) => {
				let s = &self.screens[screen];
				let edge = direction.unwrap_or_else(|| crate::placement::auto_edge(s.fences[fence].resting(), s.work, s.metrics.scale));
				self.change_settings(number, true, |own| (own.roll_direction, own.roll_edge) = (direction, edge));
			}
			Change::AutoHide(on) => self.change_settings(number, true, |own| own.auto_hide = on),
			Change::TitleBar(shown) => self.change_settings(number, true, |own| own.show_title_bar = shown),
			Change::Lock(on) => self.change_settings(number, true, |own| own.locked = on),
		}
		self.restyle();
		if matches!(change, Change::Sort(..)) {
			self.sort_again(number);
		}
		// 打开时还展开着的顺带卷起，不然看不出效果。
		let f = &self.screens[screen].fences[fence];
		if matches!(change, Change::AutoHide(_)) && f.style().hides && !f.rolled_up {
			self.toggle(screen, fence);
		}
	}

	/// 排序方面的设置变了，重新排一个标签的内容。
	pub(super) fn sort_again(&mut self, number: usize) {
		let Some((screen, fence, tab)) = self.find_tab(number) else {
			return;
		};
		let t = &self.screens[screen].fences[fence].tabs[tab];
		if t.group.desktop {
			return self.lay_out();
		}
		let mut items: Vec<Item> = t.ordered().into_iter().cloned().collect();
		sorting::sort(&mut items, &self.order_of(t));
		self.replace_items(screen, fence, tab, items);
		self.update_hover();
	}

	fn follow_global(&mut self, number: usize) -> Result<()> {
		let Some(own) = self.settings_of(number) else {
			return Ok(());
		};
		let names = customized(own);
		if names.is_empty() {
			return Ok(());
		}
		let question = Question::Message {
			title: text::follow_global_title().to_owned(),
			text: text::follow_global_confirm(&own.title, &names),
			buttons: vec![text::follow_global_button().to_owned(), text::cancel().to_owned()],
			probe: false,
		};
		self.ask(question, move |app, answer| {
			if answer == Answer::Button(0) {
				app.change_settings(number, false, |own| {
					(own.color, own.opacity, own.border, own.icon_size, own.show_icon_names) = (None, None, None, None, None);
					own.set_effect(None);
				});
				app.change_settings(number, true, |own| (own.show_title_bar, own.auto_hide) = (None, None));
				app.restyle();
			}
			Ok(())
		})
	}

	/// 问用户一件事，有了回答再做 `then`。取消了就什么也不做。
	pub(super) fn ask(&mut self, question: Question, then: impl FnOnce(&mut Self, Answer) -> Result<()> + 'static) -> Result<()> {
		if self.isolated && self.probe != "ask" {
			let answer = self.answers.pop_front();
			self.questions.push(question);
			return answer.map_or(Ok(()), |a| then(self, a));
		}
		let Some(watcher) = &self.watcher else {
			return Ok(());
		};
		self.asked += 1;
		self.waiting.insert(self.asked, Box::new(then));
		jobs::ask(self.asked, question, watcher.reporter.clone());
		Ok(())
	}

	pub(super) fn answered(&mut self, number: u64, answer: Option<Answer>) -> Result<()> {
		match (self.waiting.remove(&number), answer) {
			(Some(then), Some(answer)) => then(self, answer),
			_ => Ok(()),
		}
	}

	/// 只说一件事，不用回答。
	pub(super) fn tell(&mut self, title: &str, text: String) -> Result<()> {
		self.ask(Question::Message { title: title.to_owned(), text, buttons: vec![text::ok().to_owned()], probe: false }, |_, _| Ok(()))
	}

	/// 收起以后占着的那一条，展开着就是整个。
	pub(super) fn footprint(&self, screen: usize, fence: usize, bounds: Rect) -> Rect {
		let f = &self.screens[screen].fences[fence];
		if f.rolled_up { reveal(bounds, f.style().edge, self.screens[screen].frame(fence).strip()) } else { bounds }
	}
}
