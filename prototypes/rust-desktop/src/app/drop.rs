//! 拖着东西停在哪里会怎么放，松手以后怎么做。规则与 WPF 版 `FenceWindow.xaml.cs` 的拖放部分一致。

use windows::core::Interface;

use super::operations::holds_disk;
use super::*;
use crate::content::Highlight;
use crate::desktop::members;
use crate::operate::Task;
use crate::settings::{FenceView, SortField};
use crate::sorting;
use crate::text::{fold, same};
use crate::transfer::{Action, Allowed, Keys, Preview, accepted, choose, same_volume};

/// 拖到分区上下边缘这么近就自动滚动，每次滚这么多，都是 DIP。
const EDGE: f32 = 24.0;
const EDGE_STEP: f32 = 12.0;

/// 拖着东西停在别的标签上这么久，就切到那个标签。
const TAB_WAIT: f64 = 0.6;

/// 拖着东西停在哪个分区，怎么标出来。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Target {
	pub screen: usize,
	pub fence: usize,
	pub highlight: Option<Highlight>,
	/// 插入标记，坐标相对分区左上角。
	pub marker: Option<Rect>,
}

/// 现在松手会做什么。
pub struct Drop {
	pub target: Option<Target>,
	pub action: Action,
	what: What,
}

/// 松手时放在分区里的哪里。
#[derive(Clone, Copy, Debug)]
enum Slot {
	/// 插到第几个前面。
	Before(usize),
	/// 自由摆放时的第几列第几行。
	Cell((i32, i32)),
}

enum What {
	/// 真正移动或复制文件，之后可能还要归入一个分区，或者摆到松手的地方。
	Files { folder: PathBuf, paths: Vec<PathBuf>, then: Then },
	/// 桌面上的图标归入分区，文件不动。
	Assign { number: usize, keys: Vec<String>, slot: Option<Slot> },
	/// 在分区里换位置。
	Reorder { number: usize, keys: Vec<String>, slot: Slot },
	/// 桌面上的图标放到桌面空白处。
	Place,
}

enum Then {
	Nothing,
	Join { number: usize, slot: Option<Slot> },
	Place,
}

/// 拖着的东西允许怎么放，和按着的键。
#[derive(Clone, Copy)]
pub struct Offer {
	pub keys: Keys,
	pub allowed: Allowed,
}

impl Drop {
	/// 只换位置或者归属，不动文件。
	pub const fn quiet(&self) -> bool {
		!matches!(self.what, What::Files { .. })
	}

	/// 松手时插在指着的位置。按名称、日期等排列的分区放进去以后照常排好，不插。
	pub const fn inserts(&self) -> bool {
		matches!(self.what, What::Reorder { .. } | What::Assign { slot: Some(_), .. } | What::Files { then: Then::Join { slot: Some(_), .. }, .. })
	}

	/// 要移动或复制的文件。
	pub fn files(&self) -> &[PathBuf] {
		if let What::Files { paths, .. } = &self.what { paths } else { &[] }
	}
}

impl App {
	/// 拖着 `paths` 停在这个位置，松手会做什么。空的是不能放。
	pub fn plan_drop(&self, window: HWND, point: Point, offer: Offer, paths: &[PathBuf]) -> Option<Drop> {
		if paths.is_empty() {
			return None;
		}
		let (screen, hit) = self.hit(window, point)?;
		let carried = self.desk.as_ref().and_then(|d| d.carried.as_ref());
		let layout_only = holds_disk(paths);
		// 拖着的时候磁盘换了，或者一起拖的有哪个没了，整组都不放，免得只放了一部分。
		if layout_only && !carried.is_some_and(|c| self.still_there(&c.disks) && c.disks.len() == paths.iter().filter(|p| holds_disk(std::slice::from_ref(p))).count() && paths.iter().all(|p| self.entry(p).is_some())) {
			return None;
		}
		let own_move = |target, what| offer.allowed.moves.then_some(Drop { target, action: Action::Move, what });
		let Some(fence) = hit.fence() else {
			// 别的程序拖来的只会碰到图标，由图标自己接收。空白处由资源管理器接收。
			let desk = self.desk.as_ref().filter(|_| self.dragging_out)?;
			if carried.is_some() {
				return own_move(None, What::Place);
			}
			let folder = desk.folders.first()?.clone();
			let (action, paths) = self.choose_files(&folder, paths, offer)?;
			return Some(Drop { target: None, action, what: What::Files { folder, paths, then: Then::Place } });
		};
		let s = &self.screens[screen];
		let f = &s.fences[fence];
		let label = if let Hit::Title(_) = hit { self.tab_under(screen, fence, point) } else { None };
		let tab = &f.tabs[label.unwrap_or(f.active)];
		if tab.sealed {
			return None;
		}
		let (number, group) = (tab.number, &tab.group);
		let settings = self.desk.as_ref().and_then(|d| d.settings.fence(&group.id));
		// 只有停在展开着的内容上才看得出插到哪里。
		let inside = matches!(hit, Hit::Body(_)) && !f.collapsed;
		let frame = s.frame(fence);
		let local = f.shape(&s.metrics).local(point);
		let (slot, marker) = if frame.style.free {
			let (cell, area) = frame.free_at(frame.free_cell(f.items().iter().map(|i| i.lines)), f.tab().scroll, local);
			(Slot::Cell(cell), Some(area))
		} else {
			let (index, marker) = frame.insert_at(&f.flow, f.tab().scroll, local);
			(Slot::Before(index), marker)
		};
		let marker = marker.and_then(|m| m.intersect(frame.list()));
		let highlight = Some(label.map_or(Highlight::Fence, Highlight::Tab));
		let on = |highlight, marker| Some(Target { screen, fence, highlight, marker });

		let keys: Vec<String> = paths.iter().map(|p| p.to_string_lossy().into_owned()).collect();
		let snapshot = self.desk.as_ref().and_then(|d| d.snapshot.as_ref());
		let on_desktop = carried.is_some() || snapshot.is_some_and(|s| keys.iter().all(|k| s.find(k).is_some()));
		// 子文件夹没有自己的次序，筛选时看不到全部，都不能插到中间。
		let ordered = tab.root.is_none() && !tab.filtered();
		let reorder = settings.is_some_and(|settings| {
			if group.desktop {
				on_desktop && keys.iter().all(|k| settings.members.iter().any(|m| same(m, k)))
			} else {
				let folder = group.folder.as_deref().map(|f| fold(&f.to_string_lossy()));
				paths.iter().all(|p| p.parent().map(|p| fold(&p.to_string_lossy())) == folder)
			}
		});
		if reorder {
			return if inside && ordered { own_move(on(Some(Highlight::Edge(true)), marker), What::Reorder { number, keys, slot }) } else { None };
		}
		// 按名称、日期等排列的分区不插入，放进来以后照常排好。
		let inserts = inside && ordered && (frame.style.free || settings.is_some_and(|s| s.sort_by == SortField::Custom));
		let (slot, marker) = (inserts.then_some(slot), marker.filter(|_| inserts));
		if group.desktop && on_desktop {
			return own_move(on(highlight, marker), What::Assign { number, keys, slot });
		}
		// 映射分区里是真的文件，放不了磁盘图标，也不能只放一起拖着的那些文件。
		if layout_only {
			return None;
		}
		let folder = if group.desktop { self.desk.as_ref()?.folders.first()?.clone() } else { group.folder.clone()? };
		let (action, paths) = self.choose_files(&folder, paths, offer)?;
		let then = if group.desktop || inserts { Then::Join { number, slot } } else { Then::Nothing };
		Some(Drop { target: on(highlight, marker), action, what: What::Files { folder, paths, then } })
	}

	/// 停在分区上，但是分区自己不收：交给里面的图标，或者不让放。和正式版一样边照样亮着。
	pub fn edge(&self, window: HWND, point: Point, accepted: bool) -> Option<Target> {
		let (screen, hit) = self.hit(window, point)?;
		Some(Target { screen, fence: hit.fence()?, highlight: Some(Highlight::Edge(accepted)), marker: None })
	}

	/// 能放进 `folder` 的那些，移动还是复制。
	fn choose_files(&self, folder: &Path, paths: &[PathBuf], offer: Offer) -> Option<(Action, Vec<PathBuf>)> {
		let paths = accepted(folder, paths);
		if paths.is_empty() {
			return None;
		}
		let moves = self.prefers_move(&paths, folder);
		choose(offer.keys, offer.allowed, moves).map(|action| (action, paths))
	}

	/// 没有按键时该移动：来自桌面、来自映射分区，或者在同一个磁盘上。
	fn prefers_move(&self, paths: &[PathBuf], folder: &Path) -> bool {
		let mut own: Vec<String> = self.tabs().filter_map(|t| t.group.folder.as_ref()).map(|f| fold(&f.to_string_lossy())).collect();
		own.extend(self.desk.iter().flat_map(|d| &d.folders).map(|f| fold(&f.to_string_lossy())));
		// 演示和测试文件夹没有配置，只看是不是同一个磁盘。
		let own = if self.desk.is_some() { own } else { Vec::new() };
		paths.iter().all(|p| p.parent().is_some_and(|parent| own.contains(&fold(&parent.to_string_lossy()))) || same_volume(folder, std::slice::from_ref(p)))
	}

	/// 拖着 `paths` 停在哪个图标上，要问它自己愿不愿意接收。`own` 是分区或桌面自己能接收。
	///
	/// 自己能接收时只有停在图标的图像上才算，落在名称、空隙处仍按插入位置来：分区里多是会接收拖放的快捷方式，
	/// 整格都算的话很难找到落点，也容易误把文件交给程序打开。自己不接收时整个图标都算。
	pub fn icon_for_drop(&self, window: HWND, point: Point, own: bool, paths: &[PathBuf]) -> Option<PathBuf> {
		let at = self.item_under(window, point)?;
		let path = self.item(at).path.clone()?;
		let key = fold(&path.to_string_lossy());
		if paths.iter().any(|p| fold(&p.to_string_lossy()) == key) || (own && !self.on_picture(at, point)) {
			return None;
		}
		Some(path)
	}

	/// 这一点在图标的图像上。列表和详细信息视图的图像很小，这一行里名称左边整行高度都算。
	fn on_picture(&self, at: At, point: Point) -> bool {
		let s = &self.screens[at.screen];
		let Home::Fence(fence) = at.home else {
			return s.loose.picture(at.index).contains(point);
		};
		let (f, frame) = (&s.fences[fence], s.frame(fence));
		let cell = frame.cell(&f.flow, f.tab().scroll, at.index);
		let local = f.shape(&s.metrics).local(point);
		if f.style().view == FenceView::Icons { frame.picture(cell).contains(local) } else { cell.contains(local) && local.x < frame.name(cell).left }
	}

	/// 标出拖着的东西会交给哪个图标，马上提交。
	pub fn aim_at(&mut self, path: Option<PathBuf>) -> Result<()> {
		if self.aimed == path {
			return Ok(());
		}
		for (changed, on) in [(self.aimed.take(), false), (path.clone(), true)] {
			if let Some(at) = changed.and_then(|p| self.find_item(&p)) {
				self.mark(at, |item| item.aimed = on);
			}
		}
		self.aimed = path;
		self.commit().map(|_| ())
	}

	/// 拖着东西停在别的标签上，过一会儿就切过去，方便放进去。
	pub fn linger_on_tab(&mut self, window: HWND, point: Point) {
		let hit = self.hit(window, point);
		let found = hit.and_then(|(screen, hit)| if let Hit::Title(fence) = hit { Some((screen, fence, self.tab_under(screen, fence, point)?)) } else { None });
		let Some((screen, fence, tab)) = found.filter(|&(screen, fence, tab)| self.screens[screen].fences[fence].active != tab) else {
			self.lingering = None;
			return;
		};
		let number = self.screens[screen].fences[fence].tabs[tab].number;
		match self.lingering {
			Some((waiting, due)) if waiting == number => {
				if now() >= due {
					self.lingering = None;
					self.switch_tab(screen, fence, tab);
					self.keep_layout();
				}
			}
			_ => self.lingering = Some((number, now() + TAB_WAIT)),
		}
	}

	/// 换一处高亮，马上提交。
	pub fn highlight(&mut self, target: Option<Target>) -> Result<()> {
		if self.target == target {
			return Ok(());
		}
		for (changed, on) in [(self.target, false), (target, true)] {
			if let Some(Target { screen, fence, highlight, marker }) = changed {
				let f = &mut self.screens[screen].fences[fence];
				(f.highlight, f.marker) = if on { (highlight, marker) } else { (None, None) };
				self.refresh(screen, fence, None);
			}
		}
		self.target = target;
		self.commit().map(|_| ())
	}

	/// 拖到内容的上下边缘时滚动，好插到看不见的位置。不插的分区不滚，停在能接收的图标上时也不滚，免得它从鼠标下面跑掉。
	pub fn scroll_at_edge(&mut self, window: HWND, point: Point) {
		let Some((screen, Hit::Body(fence))) = self.hit(window, point) else {
			return;
		};
		let s = &mut self.screens[screen];
		let (scale, frame) = (s.metrics.scale, s.frame(fence));
		let list = frame.list();
		let f = &mut s.fences[fence];
		let y = point.y - f.whole().top;
		let edge = (EDGE * scale) as i32;
		let step = if y < list.top + edge { -1.0 } else if y > list.bottom - edge { 1.0 } else { return };
		let most = frame.max_scroll(&f.flow);
		let scroll = (f.tab().scroll + (step * EDGE_STEP * scale) as i32).clamp(0, most);
		if scroll != f.tab().scroll {
			f.tab_mut().scroll = scroll;
			self.refresh(screen, fence, Some(&[list]));
		}
	}

	/// 放进来了，玻璃上荡开一圈波纹。
	pub fn ripple(&mut self, window: HWND, point: Point) {
		if let Some((screen, Some(fence))) = self.hit(window, point).map(|(screen, hit)| (screen, hit.fence())) {
			let s = &mut self.screens[screen];
			let local = s.local(fence, point);
			s.fences[fence].motion.land(local, now());
			self.lively = now() + LINGER;
		}
	}

	/// 放进智能分区的文件不符合筛选条件时不会显示，看上去像拖丢了，所以说一声放到了哪里。
	fn report_filtered(&mut self, number: usize, made: &[(PathBuf, PathBuf)]) {
		let Some(tab) = self.tabs().find(|t| t.number == number && t.smart) else {
			return;
		};
		let group = &tab.group;
		let smart = self.desk.as_ref().and_then(|d| d.settings.fence(&group.id)).and_then(|f| f.smart.as_ref());
		let (Some(smart), Some(folder)) = (smart, &group.folder) else {
			return;
		};
		let current = std::time::SystemTime::now();
		let misses = |path: &&PathBuf| {
			let Ok(facts) = path.metadata() else {
				return false;
			};
			!smart.matches(path, (!facts.is_dir()).then_some(facts.len()), facts.modified().unwrap_or(current), current)
		};
		let hidden: Vec<String> = made.iter().map(|m| &m.1).filter(misses).filter_map(|p| p.file_name()).map(|n| n.to_string_lossy().into_owned()).collect();
		if hidden.is_empty() {
			return;
		}
		let (title, text) = (text::smart_drop_title(&folder.to_string_lossy()), text::smart_drop_text(&hidden, &group.title));
		log(format_args!("拖进智能分区「{}」的 {} 项不符合筛选条件", group.title, hidden.len()));
		self.notify(&title, text, None);
	}

	/// 松手了。返回这是第几件文件操作，不动文件就没有。
	pub fn finish_drop(&mut self, window: HWND, point: Point, drop: Drop) -> Option<u64> {
		self.ripple(window, point);
		match drop.what {
			What::Files { folder, paths, then } => {
				// 先登记放进来以后的路径，图标一出现就在该在的地方。已经有同名的不登记，免得把它拉进来。
				// 快捷方式叫什么做完才知道。
				let known: Vec<PathBuf> = if drop.action == Action::Link { Vec::new() } else { paths.iter().filter_map(|p| p.file_name()).map(|name| folder.join(name)).collect() };
				let expected: Vec<PathBuf> = known.iter().filter(|p| !p.exists()).cloned().collect();
				match then {
					Then::Nothing => {}
					Then::Join { number, slot } => self.join(number, &expected, slot),
					Then::Place => self.place_later(&expected, point),
				}
				let task = match drop.action {
					Action::Move => Task::Move { paths, folder },
					Action::Copy => Task::Copy { paths, folder },
					Action::Link => Task::Link { paths, folder },
				};
				let into = self.hit(window, point).and_then(|(s, hit)| hit.fence().map(|f| self.screens[s].fences[f].tabs[self.screens[s].fences[f].active].number));
				let begun = self.start_task(task, move |app, outcome| {
					if let Some(number) = into {
						app.report_filtered(number, &outcome.made);
					}
					// 重名时换了名称的，做完才知道叫什么。
					let renamed: Vec<PathBuf> = outcome.made.iter().map(|m| m.1.clone()).filter(|to| !known.contains(to)).collect();
					match then {
						Then::Join { number, slot } if !renamed.is_empty() => app.join(number, &renamed, slot),
						Then::Place if !renamed.is_empty() => app.place_later(&outcome.made.iter().map(|m| m.1.clone()).collect::<Vec<_>>(), point),
						_ => {}
					}
					Ok(())
				});
				return begun.unwrap_or_else(|error| {
					log(format_args!("放不进去：{error}"));
					None
				});
			}
			What::Assign { number, keys, slot } => self.take_in(number, &keys, slot),
			What::Reorder { number, keys, slot: Slot::Before(index) } => self.reorder(number, &keys, index),
			What::Reorder { number, keys, slot: Slot::Cell(cell) } => {
				let full = self.tabs().any(|t| t.number == number && t.group.desktop);
				let keys: Vec<String> = if full { keys } else { keys.iter().filter_map(|k| Path::new(k).file_name()).map(|n| n.to_string_lossy().into_owned()).collect() };
				self.move_to_cell(number, &keys, cell);
				self.recall_cells(number);
			}
			What::Place => self.place_carried(point),
		}
		None
	}

	/// 桌面上的图标归入分区。先排好位置，图标出现时就在松手的地方。
	fn take_in(&mut self, number: usize, keys: &[String], slot: Option<Slot>) {
		if let Some(Slot::Cell(cell)) = slot {
			self.move_to_cell(number, keys, cell);
		}
		self.assign(Some(number), keys, if let Some(Slot::Before(index)) = slot { Some(index) } else { None });
	}

	fn join(&mut self, number: usize, expected: &[PathBuf], slot: Option<Slot>) {
		let Some((screen, fence, tab)) = self.find_tab(number) else {
			return;
		};
		let group = &self.screens[screen].fences[fence].tabs[tab].group;
		if group.desktop {
			let keys: Vec<String> = expected.iter().map(|p| p.to_string_lossy().into_owned()).collect();
			self.take_in(number, &keys, slot);
			return;
		}
		let shown: Vec<String> = group.items.iter().map(|i| sorting::order_key(i, false)).collect();
		let names: Vec<String> = expected.iter().filter_map(|p| p.file_name()).map(|n| n.to_string_lossy().into_owned()).collect();
		let id = group.id.clone();
		if let Some(Slot::Cell(cell)) = slot {
			return self.move_to_cell(number, &names, cell);
		}
		if let (Some(Slot::Before(index)), Some(desk)) = (slot, &mut self.desk)
			&& let Some(settings) = desk.settings.fences.iter_mut().find(|f| f.id == id)
		{
			settings.custom_order = sorting::insert(&shown, &names, index);
			desk.save_soon();
		}
	}

	/// 在分区里换位置。次序和原来的排序一样就什么都不改，不一样就改成自定义排序。
	fn reorder(&mut self, number: usize, keys: &[String], index: usize) {
		let Some((screen, fence, tab)) = self.find_tab(number) else {
			return;
		};
		let group = &self.screens[screen].fences[fence].tabs[tab].group;
		let full = group.desktop;
		let shown: Vec<String> = group.items.iter().map(|i| sorting::order_key(i, full)).collect();
		let moving: Vec<String> = keys.iter().map(|k| if full { fold(k) } else { Path::new(k).file_name().map_or(String::new(), |n| fold(&n.to_string_lossy())) }).collect();
		// 几个一起拖时保持它们原来的先后。
		let dragged: Vec<String> = shown.iter().filter(|k| moving.contains(&fold(k))).cloned().collect();
		let order = sorting::insert(&shown, &dragged, index);
		let id = group.id.clone();
		let Some(desk) = &mut self.desk else {
			return;
		};
		let Some(settings) = desk.settings.fences.iter_mut().find(|f| f.id == id).filter(|f| order != shown || f.sort_by == SortField::Custom) else {
			return;
		};
		settings.sort_by = SortField::Custom;
		settings.custom_order = order;
		desk.save_soon();
		self.sort_again(number);
	}

	/// 开始从本程序拖出这些项目，`from` 是按下鼠标的位置。
	pub(super) fn begin_drag_out(&mut self, at: At, paths: &[PathBuf], from: Point) {
		self.dragging_out = true;
		let desktop = self.origin(at).is_none();
		let disks = paths.iter().filter_map(|p| self.disk(p)).cloned().collect();
		let Some(desk) = &mut self.desk else {
			return;
		};
		if desktop {
			let keys: Vec<String> = paths.iter().map(|p| p.to_string_lossy().into_owned()).collect();
			let fenced = members::fenced(&desk.settings.fences);
			let loose = keys.iter().all(|k| !fenced.contains(&fold(k)));
			let cells = if loose { keys.iter().filter_map(|k| Some((fold(k), *desk.cells.get(&fold(k))?))).collect() } else { Default::default() };
			desk.carried = Some(desk::Carried { keys, from, cells, disks });
		}
		self.screens.iter_mut().for_each(|s| s.capture(true));
		self.peek_dragged();
	}

	/// 从 `at` 拖起 `count` 个图标时拖着走的样子，和原来的图标重合。`point` 是鼠标现在的位置。
	pub(super) fn preview(&self, at: At, count: usize, point: Point) -> Result<Preview> {
		let (s, item) = (&self.screens[at.screen], self.item(at));
		let layer = |area: Rect| self.gpu.create_temporary_layer(area.width(), area.height());
		let (area, drawn) = match at.home {
			Home::Desktop => {
				let bounds = s.loose.icons()[at.index].closed;
				let layer = layer(bounds)?;
				self.painter.paint_loose_dragged(&layer.texture.cast()?, s.loose.look(), item, count, &s.loose.mask().item(true, false))?;
				(bounds, layer)
			}
			Home::Fence(fence) => {
				let (f, frame) = (&s.fences[fence], s.frame(fence));
				let cell = frame.cell(&f.flow, f.tab().scroll, at.index);
				let face = frame.face(cell);
				let layer = layer(face)?;
				self.painter.paint_fence_dragged(&layer.texture.cast()?, &frame, cell, item, count, &f.tab().mask.item(true, false))?;
				(face.offset(f.whole().left, f.whole().top), layer)
			}
		};
		let grip = Point { x: (point.x - area.left).clamp(0, area.width()), y: (point.y - area.top).clamp(0, area.height()) };
		Ok(Preview { pixels: crate::snapshot::read(&self.gpu, &drawn)?, width: area.width(), height: area.height(), grip })
	}

	/// 这个窗口是不是分区和图标接鼠标的。
	pub fn owns(&self, window: HWND) -> bool {
		self.screens.iter().any(|s| s.owns(window))
	}

	/// 正从本程序拖着哪些桌面图标，包括没有文件的系统图标。
	pub fn carried(&self) -> Option<Vec<PathBuf>> {
		let carried = self.desk.as_ref()?.carried.as_ref()?;
		Some(carried.keys.iter().map(PathBuf::from).collect())
	}

	/// 拖放结束了，不管有没有放下。
	pub fn end_drag_out(&mut self) {
		self.dragging_out = false;
		if let Some(desk) = &mut self.desk {
			desk.carried = None;
		}
		self.screens.iter_mut().for_each(|s| s.capture(false));
		if self.peeking.as_ref().is_some_and(|p| p.dragging) {
			self.end_peek(true);
		}
	}
}
