//! 分区菜单和图标菜单里属于本程序的条目：怎么排、现在勾着哪个、选中以后做什么。结构与 WPF 版 `FenceWindow.FenceMenuItems` 一致。

use super::fences::{Fresh, TEMPLATES};
use super::operations::holds_disk;
use super::*;
use crate::align::Arrange;
use crate::disk::Disk;
use crate::entries::{Entry, What};
use crate::frame::reveal;
use crate::jobs::Menu;
use crate::launch::Opening;
use crate::menu::{Choice, Request, Subject};
use crate::operate::{Task, clipboard_has_files};
use crate::settings::icons::IconOptions;
use crate::settings::{BackgroundEffect, FenceSettings, FenceView, HideTarget, IconSizeMode, RollEdge, SortField};
use crate::sorting::order_key;
use crate::text;

/// 菜单里的一条命令。分区按标签的编号来指，菜单开着的时候分区的次序可能会变。
#[derive(Clone, Debug, PartialEq)]
pub(super) enum Command {
	/// 新建分区。放在第几个显示器上，指定了位置就放在那里。
	New(Fresh, usize, Option<Rect>),
	Paste(usize),
	NewFolder(usize),
	Refresh(usize),
	Set(usize, Change),
	/// 自己挑背景颜色，后一项是一开始选中的。
	PickColor(usize, [u8; 3]),
	/// 用滑块调不透明度。
	PickOpacity(usize),
	/// 调一个标签的图标大小和间距。
	PickIcons(usize),
	/// 单独调这个分区的玻璃材质。
	EditGlass(usize),
	/// 改智能分区的条件。
	EditSmart(usize),
	/// 把这个分区的外观照搬到其他全部分区。
	ApplyToAll(usize),
	/// 单独改过的外观都改回跟随全局设置。
	FollowGlobal(usize),
	Rename(usize),
	/// 挪到第几个标签。
	MoveTab(usize, usize),
	Detach(usize),
	Roll(usize),
	/// 上密码锁，或者取消。
	Password(usize),
	OpenFolder(usize),
	CopyPath(usize),
	ChangeFolder(usize),
	Delete(usize),
	/// 从这个分区移到桌面上。桌面分区的只改归属，映射分区的真的移动文件。
	MoveOut(usize, Vec<PathBuf>),
	/// 打开这些图标，里面有磁盘图标。
	OpenItems(Vec<PathBuf>),
	Pin(usize, Vec<String>, bool),
	/// 换成这种高亮，没有颜色就是取消。
	Highlight(Vec<PathBuf>, Option<String>),
	/// 自己挑高亮的颜色，后一项是一开始选中的。
	PickHighlight(Vec<PathBuf>, String),
	/// 以后把这类文件都放到第几个分区。
	AddRule(usize, Vec<PathBuf>),
	/// 在框好的地方新建分区，收进这些图标。
	Draw(usize, Rect, Vec<String>),
	Organize,
	/// 把这些分区排整齐。
	Arrange(Vec<usize>, Arrange),
	/// 双击桌面时藏哪些。
	HideTarget(HideTarget),
	LockAll(bool),
	/// 取不取动态壁纸的画面。
	AutoCapture(bool),
	/// 打开或者关掉隐私模式。
	Privacy(bool),
	ResetPositions,
	/// 打开或者关掉开机启动。
	Autostart,
	Settings,
	/// 打开赞助版的商品页。
	Support,
	/// 打开「关于」页，检查新版本。
	CheckUpdate,
	/// 换回经典版。
	FindClassic,
	Exit,
}

/// 菜单怎么弹出。
#[derive(Clone, Debug, Default)]
pub(super) struct Manner {
	/// 按着 Shift 点的，要显示扩展的命令。
	pub(super) extended: bool,
	/// 松开右键的时刻，没有就是现在。
	pub(super) started: Option<f64>,
	/// 弹在这个位置的上面。
	pub(super) above: bool,
	/// 里面有哪些磁盘图标。
	pub(super) disks: Vec<Disk>,
}

/// 弹出过的一个菜单。
pub(super) struct Offered {
	menu: u64,
	/// 各条是什么命令。
	pub(super) commands: Vec<Command>,
	/// 从哪个图标弹出的。
	from: Option<PathBuf>,
	disks: Vec<Disk>,
}

/// 改分区的哪一项设置。
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Change {
	Sort(SortField, bool),
	/// 换成自由摆放。
	Free,
	/// 自由摆放时去掉空格。
	Compact,
	/// 换一种视图，后一项空的是大小不变。
	View(FenceView, Option<IconSizeMode>),
	Names(Option<bool>),
	Color(Option<[u8; 3]>),
	Effect(Option<BackgroundEffect>),
	/// 不再单独设不透明度。
	GlobalOpacity,
	/// 图标的大小和间距都跟随全局。
	GlobalIcons,
	Border(Option<bool>),
	/// 玻璃不再单独设材质。
	GlobalMaterial,
	/// 空的是自动。
	Roll(Option<RollEdge>),
	AutoHide(Option<bool>),
	TitleBar(Option<bool>),
	Lock(bool),
}

/// 正在排的一个菜单，条目的编号就是命令的次序。
#[derive(Default)]
pub(super) struct Offer(Vec<Command>);

impl Offer {
	/// 排好了，条目和命令一起交出去。
	pub(super) fn finish(self, entries: Vec<Entry>) -> (Vec<Entry>, Vec<Command>) {
		(entries, self.0)
	}

	pub(super) fn item(&mut self, text: impl Into<String>, command: Command) -> Entry {
		self.0.push(command);
		Entry { text: text.into(), kind: What::Choice(self.0.len() as u32 - 1), ..Default::default() }
	}

	/// 新建智能分区能选的几种。
	pub(super) fn smart(&mut self, screen: usize, at: Option<Rect>) -> Vec<Entry> {
		let mut entries: Vec<Entry> = TEMPLATES.iter().enumerate().map(|(i, t)| self.item((t.title)(), Command::New(Fresh::Smart(i), screen, at))).collect();
		entries.extend([Entry::default(), self.item(text::custom_conditions(), Command::New(Fresh::Custom, screen, at))]);
		entries
	}

	/// 几项里选一项，`on` 是现在就是它。
	pub(super) fn radio(&mut self, text: impl Into<String>, on: bool, command: Command) -> Entry {
		Entry { radio: true, checked: on, ..self.item(text, command) }
	}

	/// 跟随全局或者单独设成 `choices` 里的一项。
	pub(super) fn overriding<const N: usize>(&mut self, now: Option<bool>, choices: [(&str, bool); N], global: &str, command: impl Fn(Option<bool>) -> Command) -> Vec<Entry> {
		let mut entries: Vec<Entry> = choices.into_iter().map(|(text, value)| self.radio(text, now == Some(value), command(Some(value)))).collect();
		entries.push(Entry::default());
		entries.push(self.radio(global, now.is_none(), command(None)));
		entries
	}
}

pub(super) fn open(text: impl Into<String>, inner: Vec<Entry>) -> Entry {
	Entry { text: text.into(), kind: What::Open(inner), ..Default::default() }
}

/// `enabled` 为假时这一条是灰的。
pub(super) fn when(enabled: bool, entry: Entry) -> Entry {
	Entry { disabled: !enabled, ..entry }
}

const SORTS: [SortField; 5] = [SortField::Name, SortField::Type, SortField::Size, SortField::Modified, SortField::Custom];
const EDGES: [RollEdge; 4] = [RollEdge::Top, RollEdge::Bottom, RollEdge::Left, RollEdge::Right];

/// 单独改过、没有跟随全局的设置叫什么。
fn customized(fence: &FenceSettings) -> Vec<&'static str> {
	let icons = fence.icon_options();
	let names = [
		(fence.color.is_some(), text::menu_background_color()),
		(fence.opacity.is_some(), text::menu_opacity()),
		(fence.effect().is_some(), text::menu_background_effect()),
		(fence.border.is_some(), text::menu_border()),
		(icons.size.is_some(), text::menu_icon_size()),
		(icons.wide.is_some(), text::icons::horizontal()),
		(icons.tall.is_some(), text::icons::vertical()),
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

	/// 分区菜单的条目，作用于当前标签。`alone` 是没有插在文件夹的系统菜单里，那里已经有粘贴和新建。
	pub(super) fn fence_entries(&self, screen: usize, fence: usize, alone: bool) -> Option<(Vec<Entry>, Vec<Command>)> {
		let f = &self.screens[screen].fences[fence];
		let number = f.tab().number;
		let (all, own) = (&self.desk.as_ref()?.settings, self.settings_of(number)?);
		// 锁着时不能往里面放东西，也不能去资源管理器里看。
		let (line, there) = (Entry::default, !f.tab().missing && !f.tab().sealed);
		let set = |change: Change| Command::Set(number, change);
		let mut offer = Offer::default();
		let o = &mut offer;
		let smart = o.smart(screen, None);
		let mut entries: Vec<Entry> = self.arrange_entry(o, screen, fence).into_iter().collect();
		entries.push(open(
			text::menu_new(),
			vec![
				o.item(text::menu_new_fence(), Command::New(Fresh::Empty, screen, None)),
				o.item(text::menu_new_portal_fence(), Command::New(Fresh::Folder, screen, None)),
				open(text::menu_new_smart_fence(), smart),
			],
		));
		entries.push(line());
		if alone {
			// 自动测试不看剪贴板，当作里面有文件。
			entries.push(when(there && (self.isolated || clipboard_has_files()), o.item(text::menu_paste(), Command::Paste(number))));
			entries.push(when(there, o.item(text::menu_new_folder(), Command::NewFolder(number))));
		}
		entries.extend([o.item(text::menu_refresh(), Command::Refresh(number)), line()]);

		let (by, down) = (own.sort_by, own.sort_descending);
		let mut sort: Vec<Entry> = SORTS.into_iter().map(|field| o.radio(text::sort_field_name(field), !own.free_layout && by == field, set(Change::Sort(field, down)))).collect();
		sort.push(o.radio(text::menu_free_layout(), own.free_layout, set(Change::Free)));
		let ordered = by != SortField::Custom && !own.free_layout;
		sort.push(line());
		sort.push(when(ordered, o.radio(text::menu_ascending(), !down, set(Change::Sort(by, false)))));
		sort.push(when(ordered, o.radio(text::menu_descending(), down, set(Change::Sort(by, true)))));
		if own.free_layout {
			sort.push(line());
			sort.push(when(!own.free_cells.is_empty(), o.item(text::menu_compact_layout(), set(Change::Compact))));
		}
		entries.push(open(text::menu_sort_by(), sort));

		let (icons, options) = (own.view == FenceView::Icons, own.icon_options());
		let size = options.resolve(all.icon_layout()).size;
		let preset = IconSizeMode::exactly(size);
		let mut view: Vec<Entry> =
			IconSizeMode::ALL.into_iter().map(|s| o.radio(text::icon_size_name(s), icons && preset == Some(s), set(Change::View(FenceView::Icons, Some(s))))).collect();
		if preset.is_none() {
			view.push(o.radio(text::icons::custom_size(size), icons, set(Change::View(FenceView::Icons, None))));
		}
		view.push(o.radio(text::menu_list(), own.view == FenceView::List, set(Change::View(FenceView::List, None))));
		view.push(o.radio(text::menu_details(), own.view == FenceView::Details, set(Change::View(FenceView::Details, None))));
		view.push(line());
		view.push(when(icons, o.item(text::icons::adjust(), Command::PickIcons(number))));
		view.push(Entry { checked: options == IconOptions::default(), ..o.item(text::icons::menu_global(), set(Change::GlobalIcons)) });
		entries.push(open(text::menu_view(), view));

		entries.extend([open(text::menu_appearance(), self.appearance_entries(o, number, own)), line(), o.item(text::menu_rename_fence(), Command::Rename(number))]);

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
		entries.push(open(
			text::menu_lock(),
			vec![
				Entry { checked: own.locked, ..o.item(text::menu_lock_position(), set(Change::Lock(!own.locked))) },
				Entry { checked: own.password_locked, ..o.item(text::lock::menu_password_lock(), Command::Password(number)) },
			],
		));
		if own.is_portal {
			let mut folder = vec![when(there, o.item(text::menu_open_folder(), Command::OpenFolder(number))), o.item(text::menu_copy_path(), Command::CopyPath(number))];
			folder.push(if own.smart.is_some() {
				o.item(text::menu_edit_smart_filter(), Command::EditSmart(number))
			} else {
				o.item(text::menu_change_folder(), Command::ChangeFolder(number))
			});
			entries.push(open(text::menu_folder(), folder));
		}
		let count = customized(own).len();
		entries.extend([
			line(),
			when(count > 0, o.item(text::menu_follow_global_all(count), Command::FollowGlobal(number))),
			o.item(text::menu_app_settings(), Command::Settings),
			o.item(text::menu_delete_fence(), Command::Delete(number)),
		]);
		Some((entries, offer.0))
	}

	/// 图标菜单里加的条目。`at` 是点中的图标，`paths` 是一起带上的全部。
	fn item_entries(&self, at: At, paths: &[PathBuf]) -> (Vec<Entry>, Vec<Command>) {
		let mut offer = Offer::default();
		let mut entries: Vec<Entry> = self.highlight_entry(&mut offer, paths).into_iter().collect();
		let Home::Fence(fence) = at.home else {
			return (entries, offer.0);
		};
		let tab = self.screens[at.screen].fences[fence].tab();
		let Some(own) = self.settings_of(tab.number) else {
			return (entries, offer.0);
		};
		let out = if own.is_portal { text::menu_move_to_desktop() } else { text::menu_move_out() };
		entries.push(offer.item(out, Command::MoveOut(tab.number, paths.to_vec())));
		// 自由摆放时位置由格子决定，没有置顶。
		let keys: Vec<String> = tab.group.items.iter().filter(|i| i.selected).map(|i| order_key(i, !own.is_portal)).collect();
		if !keys.is_empty() && !own.free_layout && tab.root.is_none() {
			let pinned = keys.iter().all(|k| own.pinned.iter().any(|p| text::same(p, k)));
			entries.push(offer.item(if pinned { text::menu_unpin() } else { text::menu_pin() }, Command::Pin(tab.number, keys, !pinned)));
		}
		// 映射分区显示的是文件夹本身，整理规则只往桌面分区里归。磁盘图标没有类型。
		if !own.is_portal && !holds_disk(paths) {
			entries.push(offer.item(text::menu_add_rule(), Command::AddRule(tab.number, paths.to_vec())));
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
			self.focus = self.zone(target);
			self.lead = self.item(target).path.clone();
			self.anchor.clone_from(&self.lead);
			return self.item_menu(target, point, extended, started);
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
		self.focus = Some(self.screens[screen].fences[fence].tab().number);
		let subject = self.subject_at(window, point);
		self.fence_menu(screen, fence, subject, point, extended, started);
	}

	/// 弹出选中图标的菜单，`at` 是从哪个图标发起的。
	pub(super) fn item_menu(&mut self, at: At, point: Point, extended: bool, started: f64) {
		let paths = self.gather(at);
		if paths.is_empty() {
			return;
		}
		let (mut entries, mut commands) = self.item_entries(at, &paths);
		let disks: Vec<Disk> = paths.iter().filter_map(|p| self.disk(p)).cloned().collect();
		let subject = if holds_disk(&paths) {
			// 系统的菜单只有资源管理器里才取得到，这里只给「打开」和本程序自己的。
			let ready = !disks.is_empty() && disks.iter().all(Disk::can_open);
			let open = Entry { main: true, disabled: !ready, text: text::settings::open().to_owned(), kind: What::Choice(commands.len() as u32), ..Default::default() };
			commands.push(Command::OpenItems(paths));
			entries.splice(0..0, [open, Entry::default()]);
			Subject::Own
		} else {
			Subject::Items(paths)
		};
		self.show_menu(subject, (entries, commands), point, Manner { extended, started: Some(started), above: false, disks });
	}

	pub(super) fn fence_menu(&mut self, screen: usize, fence: usize, subject: Subject, point: Point, extended: bool, started: f64) {
		if let Some(offer) = self.fence_entries(screen, fence, subject == Subject::Own) {
			self.show_menu(subject, offer, point, Manner { extended, started: Some(started), ..Default::default() });
		}
	}

	/// 分区内容的背景菜单是关于什么的。文件夹不在了就没有。
	pub(super) fn inside(&self, screen: usize, fence: usize) -> Subject {
		let tab = self.screens[screen].fences[fence].tab();
		tab.group.folder.clone().filter(|_| !tab.missing && !tab.sealed).map_or(Subject::Own, Subject::Inside)
	}

	/// 标题栏上的菜单按钮，菜单弹在它的左下角。
	pub(super) fn button_menu(&mut self, screen: usize, fence: usize) {
		let s = &self.screens[screen];
		let (whole, frame) = (s.fences[fence].whole(), s.frame(fence));
		let area = frame.buttons().into_iter().find(|b| b.0 == Button::Menu).map_or_else(Rect::default, |b| frame.button_face(b.1)).offset(whole.left, whole.top);
		if let Some(offer) = self.fence_entries(screen, fence, true) {
			self.show_menu(Subject::Own, offer, Point { x: area.left, y: area.bottom }, Manner::default());
		}
	}

	/// 在这里点右键，系统菜单是关于什么的。
	pub(super) fn subject_at(&self, window: HWND, point: Point) -> Subject {
		if let Some(target) = self.item_under(window, point) {
			return self.subject_of(target);
		}
		match self.hit(window, point) {
			Some((screen, Hit::Body(fence))) => self.inside(screen, fence),
			_ => Subject::Own,
		}
	}

	pub(super) fn show_menu(&mut self, subject: Subject, (entries, commands): (Vec<Entry>, Vec<Command>), point: Point, Manner { extended, started, above, disks }: Manner) {
		/// 菜单关掉以后，选中的编号可能晚一点才到，前几个菜单的命令还留着。
		const KEEP: usize = 4;
		let started = started.unwrap_or_else(now);
		let probe = std::mem::take(&mut self.probe).to_owned();
		self.prepare_menu(subject.clone(), true);
		if let Some(menu) = self.ready_menu.take() {
			self.menus += 1;
			self.popped = Some(menu.number);
			let from = self.lead.clone().filter(|_| matches!(subject, Subject::Items(_)));
			self.offered.push_back(Offered { menu: menu.number, commands, from, disks });
			if self.offered.len() > KEEP {
				self.offered.pop_front();
			}
			let system = self.has_system(&subject);
			menu.show(Request { point, above, extended, started, probe, entries, system, subject, ..Default::default() });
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
				self.drawing_closed(menu)
			}
			Choice::Own(index) => {
				let Some(offered) = self.offered.iter().find(|o| o.menu == menu) else {
					return Ok(());
				};
				if !self.still_there(&offered.disks) {
					log("菜单开着的时候磁盘换了或者拔掉了，选的命令不做");
					return Ok(());
				}
				let command = offered.commands.get(index as usize).cloned();
				command.map_or(Ok(()), |c| self.run(c))
			}
			Choice::Rename => {
				let from = self.offered.iter().find(|o| o.menu == menu).and_then(|o| o.from.clone());
				from.and_then(|path| self.find_item(&path)).map_or(Ok(()), |at| self.begin_rename(at))
			}
			Choice::Leave => {
				self.yield_to_app();
				launch::forget();
				Ok(())
			}
			Choice::Open => {
				let from = self.offered.iter().find(|o| o.menu == menu).and_then(|o| o.from.clone());
				match from.as_ref().map(|path| (path, self.find_item(path))) {
					Some((_, Some(at))) => self.open_chosen(at),
					Some((path, None)) => log(format_args!("菜单里选了打开，{} 已经不在了", path.display())),
					None => log("菜单里选了打开，不知道是哪一个"),
				}
				Ok(())
			}
		}
	}

	pub(super) fn close_menus(&self) {
		self.open_menus.iter().for_each(Menu::close);
	}

	pub(super) fn run(&mut self, command: Command) -> Result<()> {
		match command {
			Command::New(fresh, screen, at) => return self.new_fence(fresh, screen, at),
			Command::Paste(number) => return self.paste(Some(number)),
			Command::NewFolder(number) => return self.new_folder(number),
			Command::Refresh(number) => self.refresh_fence(number),
			Command::Set(number, change) => self.set(number, change),
			Command::PickColor(number, start) => return self.pick_color(number, start),
			Command::PickOpacity(number) => self.pick_opacity(number),
			Command::PickIcons(number) => self.open_icons(Some(number)),
			Command::EditGlass(number) => self.open_glass(Some(number), false),
			Command::EditSmart(number) => self.edit_smart(number),
			Command::ApplyToAll(number) => return self.apply_to_all(number),
			Command::FollowGlobal(number) => return self.follow_global(number),
			Command::Rename(number) => return self.edit_title(number),
			Command::MoveTab(number, to) => self.move_tab(number, to),
			Command::Detach(number) => return self.detach_tab(number),
			Command::Roll(number) => {
				if let Some((screen, fence, _)) = self.find_tab(number) {
					self.toggle(screen, fence);
				}
			}
			Command::Password(number) => self.toggle_password(number),
			Command::OpenFolder(number) => {
				let folder = self.find_tab(number).and_then(|(s, f, t)| self.screens[s].fences[f].tabs[t].group.folder.clone());
				self.hand_over_to_explorer(folder.map(|path| Opening::new(path.file_name().unwrap_or(path.as_os_str()).to_string_lossy().into_owned(), path, true)).into_iter().collect());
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
			Command::OpenItems(paths) => {
				let all: Vec<At> = paths.iter().filter_map(|p| self.find_item(p)).collect();
				return if all.len() == paths.len() { self.open_all(&all) } else { Ok(()) };
			}
			Command::MoveOut(number, paths) => {
				if self.settings_of(number).is_some_and(|s| s.is_portal) {
					if let Some(folder) = self.desk.as_ref().and_then(|d| d.folders.first()).cloned() {
						return self.operate(Task::Move { paths, folder }, |_, _| Ok(()));
					}
				} else {
					let keys: Vec<String> = paths.iter().map(|p| p.to_string_lossy().into_owned()).collect();
					self.assign(None, &keys, None);
				}
			}
			Command::Highlight(paths, color) => self.set_highlight(&paths, color.as_deref()),
			Command::PickHighlight(paths, start) => self.pick_highlight(paths, &start)?,
			Command::AddRule(number, paths) => self.add_rule(number, paths),
			Command::Draw(screen, at, keys) => return self.create_drawn(screen, at, &keys),
			Command::Organize => self.organize(),
			Command::Arrange(chosen, how) => return self.arrange(&chosen, how),
			Command::HideTarget(target) => self.set_hide_target(target),
			Command::LockAll(on) => self.lock_all(on),
			Command::AutoCapture(on) => self.set_auto_capture(on),
			Command::Privacy(on) => self.set_privacy(on),
			Command::ResetPositions => return self.reset_positions().map(|_| ()),
			Command::Autostart => self.set_autostart(),
			Command::Settings => self.open_settings(None),
			Command::Support => self.support(),
			Command::CheckUpdate => self.show_updates(),
			Command::FindClassic => self.show_switch(),
			Command::Exit => self.quit = true,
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

	pub(super) fn set(&mut self, number: usize, change: Change) {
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
			// 只在图标视图里起作用，从现在的样子开始。
			Change::Free => self.change_settings(number, false, |own| {
				own.view = FenceView::Icons;
				// 已经是自由摆放时只切回图标视图，摆好的留着。
				if !std::mem::replace(&mut own.free_layout, true) {
					own.free_cells.clear();
				}
			}),
			Change::Compact => self.change_settings(number, false, |own| own.free_cells.clear()),
			// 选预设只改大小，间距留着。
			Change::View(view, size) => {
				self.close_icons(|edited| edited.is_none_or(|n| n == number));
				self.change_settings(number, false, |own| {
					own.view = view;
					if let Some(size) = size {
						own.set_icon_options(IconOptions { size: Some(size.dip()), ..own.icon_options() });
					}
				});
			}
			Change::GlobalIcons => {
				self.close_icons(|edited| edited.is_none_or(|n| n == number));
				self.change_settings(number, false, |own| own.set_icon_options(IconOptions::default()));
			}
			Change::Color(color) => self.change_settings(number, false, |own| own.color = color.map(|[r, g, b]| format!("#{r:02X}{g:02X}{b:02X}"))),
			Change::Effect(effect) => {
				if self.settings_of(number).is_some_and(|own| own.effect() != effect) {
					self.close_glass(|edited| edited == Some(number));
				}
				self.change_settings(number, false, |own| own.set_effect(effect));
			}
			Change::GlobalOpacity => {
				self.close_opacity(Some(number));
				self.change_settings(number, false, |own| own.opacity = None);
			}
			Change::Border(shown) => self.change_settings(number, false, |own| own.border = shown),
			Change::GlobalMaterial => {
				self.close_glass(|edited| edited == Some(number));
				self.change_settings(number, false, |own| own.glass_material = None);
			}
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
		if matches!(change, Change::Free | Change::Compact) {
			self.recall_cells(number);
		}
		if matches!(change, Change::Sort(..)) {
			if matches!(change, Change::Sort(SortField::Type, _))
				&& let Some(watcher) = &mut self.watcher
			{
				watcher.ask(files::Request::ByKind(number));
			}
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
		self.put_in_order(screen, fence, tab, &mut items);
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
				app.close_opacity(Some(number));
				app.close_glass(|edited| edited == Some(number));
				app.close_icons(|edited| edited == Some(number));
				app.change_settings(number, false, |own| {
					(own.color, own.opacity, own.border, own.show_icon_names) = (None, None, None, None);
					own.set_icon_options(IconOptions::default());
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
