//! 拖着东西停在哪里会怎么放，松手以后怎么做。规则与 WPF 版 `FenceWindow.xaml.cs` 的拖放部分一致。

use super::*;
use crate::content::Highlight;
use crate::desktop::members;
use crate::settings::SortField;
use crate::sorting;
use crate::text::{fold, same};
use crate::transfer::{Action, Keys, accepted, choose, same_volume};

/// 拖到分区上下边缘这么近就自动滚动，每次滚这么多，都是 DIP。
const EDGE: f32 = 24.0;
const EDGE_STEP: f32 = 12.0;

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

enum What {
	/// 真正移动或复制文件，之后可能还要归入一个分区，或者摆到松手的地方。
	Files { folder: PathBuf, paths: Vec<PathBuf>, then: Then },
	/// 桌面上的图标归入分区，文件不动。
	Assign { number: usize, keys: Vec<String>, index: Option<usize> },
	/// 在分区里换位置。
	Reorder { number: usize, keys: Vec<String>, index: usize },
	/// 桌面上的图标放到桌面空白处。
	Place,
}

enum Then {
	Nothing,
	Join { number: usize, index: Option<usize> },
	Place,
}

/// 拖着的东西允许怎么放，和按着的键。
#[derive(Clone, Copy)]
pub struct Offer {
	pub keys: Keys,
	pub can_move: bool,
	pub can_copy: bool,
}

impl App {
	/// 拖着 `paths` 停在这个位置，松手会做什么。空的是不能放。
	pub fn plan_drop(&self, window: HWND, point: Point, offer: Offer, paths: &[PathBuf]) -> Option<Drop> {
		if paths.is_empty() {
			return None;
		}
		let (screen, hit) = self.hit(window, point)?;
		let carried = self.desk.as_ref().and_then(|d| d.carried.as_ref());
		let own_move = |target, what| offer.can_move.then_some(Drop { target, action: Action::Move, what });
		let (Hit::Title(fence) | Hit::Chevron(fence) | Hit::Body(fence)) = hit else {
			// 别的程序拖来的只会碰到图标，图标接收拖放在后面的阶段做。空白处由资源管理器接收。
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
		let (number, group) = (tab.number, &tab.group);
		let settings = self.desk.as_ref().and_then(|d| d.settings.fence(&group.id));
		// 只有停在展开着的内容上才看得出插到哪里。
		let inside = matches!(hit, Hit::Body(_)) && !f.collapsed;
		let local = Point { x: point.x - f.bounds.left, y: point.y - f.bounds.top };
		let (index, marker) = s.metrics.insert_at(f.size(), f.items().len(), f.tab().scroll, local);
		let marker = marker.and_then(|m| m.intersect(s.metrics.body(f.size())));
		let highlight = Some(label.map_or(Highlight::Fence, Highlight::Tab));
		let on = |highlight, marker| Some(Target { screen, fence, highlight, marker });

		let keys: Vec<String> = paths.iter().map(|p| p.to_string_lossy().into_owned()).collect();
		let snapshot = self.desk.as_ref().and_then(|d| d.snapshot.as_ref());
		let on_desktop = carried.is_some() || snapshot.is_some_and(|s| keys.iter().all(|k| s.find(k).is_some()));
		let reorder = settings.is_some_and(|settings| {
			if group.desktop {
				on_desktop && keys.iter().all(|k| settings.members.iter().any(|m| same(m, k)))
			} else {
				let folder = group.folder.as_deref().map(|f| fold(&f.to_string_lossy()));
				paths.iter().all(|p| p.parent().map(|p| fold(&p.to_string_lossy())) == folder)
			}
		});
		if reorder {
			return if inside { own_move(on(None, marker), What::Reorder { number, keys, index }) } else { None };
		}
		// 按名称、日期等排列的分区不插入，放进来以后照常排好。
		let inserts = inside && settings.is_some_and(|s| s.sort_by == SortField::Custom);
		let (index, marker) = (inserts.then_some(index), marker.filter(|_| inserts));
		if group.desktop && on_desktop {
			return own_move(on(highlight, marker), What::Assign { number, keys, index });
		}
		let folder = if group.desktop { self.desk.as_ref()?.folders.first()?.clone() } else { group.folder.clone()? };
		let (action, paths) = self.choose_files(&folder, paths, offer)?;
		let then = if group.desktop || inserts { Then::Join { number, index } } else { Then::Nothing };
		Some(Drop { target: on(highlight, marker), action, what: What::Files { folder, paths, then } })
	}

	/// 能放进 `folder` 的那些，移动还是复制。
	fn choose_files(&self, folder: &Path, paths: &[PathBuf], offer: Offer) -> Option<(Action, Vec<PathBuf>)> {
		let paths = accepted(folder, paths);
		if paths.is_empty() {
			return None;
		}
		let Offer { keys, can_move, can_copy } = offer;
		let moves = self.prefers_move(&paths, folder);
		choose(keys, can_move, can_copy, moves).map(|action| (action, paths))
	}

	/// 没有按键时该移动：来自桌面、来自映射分区，或者在同一个磁盘上。
	fn prefers_move(&self, paths: &[PathBuf], folder: &Path) -> bool {
		let mut own: Vec<String> = self.tabs().filter_map(|t| t.group.folder.as_ref()).map(|f| fold(&f.to_string_lossy())).collect();
		own.extend(self.desk.iter().flat_map(|d| &d.folders).map(|f| fold(&f.to_string_lossy())));
		// 演示和测试文件夹没有配置，只看是不是同一个磁盘。
		let own = if self.desk.is_some() { own } else { Vec::new() };
		paths.iter().all(|p| p.parent().is_some_and(|parent| own.contains(&fold(&parent.to_string_lossy()))) || same_volume(folder, std::slice::from_ref(p)))
	}

	/// 换一处高亮，马上提交：系统拖放期间没有别的机会。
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

	/// 拖到内容的上下边缘时滚动，好放到看不见的位置。
	pub fn scroll_at_edge(&mut self, window: HWND, point: Point) {
		let Some((screen, Hit::Body(fence))) = self.hit(window, point) else {
			return;
		};
		let s = &mut self.screens[screen];
		let (scale, body) = (s.metrics.scale, s.metrics.body(s.fences[fence].size()));
		let f = &mut s.fences[fence];
		let y = point.y - f.bounds.top;
		let edge = (EDGE * scale) as i32;
		let step = if y < body.top + edge { -1.0 } else if y > body.bottom - edge { 1.0 } else { return };
		let most = s.metrics.max_scroll(f.size(), f.items().len());
		let scroll = (f.tab().scroll + (step * EDGE_STEP * scale) as i32).clamp(0, most);
		if scroll != f.tab().scroll {
			f.tab_mut().scroll = scroll;
			self.refresh(screen, fence, Some(&[body]));
		}
	}

	/// 松手了。
	pub fn finish_drop(&mut self, window: HWND, point: Point, drop: Drop) {
		// 玻璃上荡开一圈波纹。
		if let Some((screen, Hit::Title(fence) | Hit::Chevron(fence) | Hit::Body(fence))) = self.hit(window, point) {
			let s = &mut self.screens[screen];
			let local = s.local(fence, point);
			s.fences[fence].motion.land(local, now());
			self.lively = now() + LINGER;
		}
		match drop.what {
			What::Files { folder, paths, then } => {
				// 先登记放进来以后的路径，图标一出现就在该在的地方。已经有同名的不登记，免得把它拉进来。
				let expected: Vec<PathBuf> = paths.iter().filter_map(|p| p.file_name()).map(|name| folder.join(name)).filter(|p| !p.exists()).collect();
				match then {
					Then::Nothing => {}
					Then::Join { number, index } => self.join(number, &expected, index),
					Then::Place => self.place_later(&expected, point),
				}
				if let Some(watcher) = &self.watcher {
					jobs::transfer(drop.action, folder, paths, watcher.reporter.clone());
				}
			}
			What::Assign { number, keys, index } => self.assign(Some(number), &keys, index),
			What::Reorder { number, keys, index } => self.reorder(number, &keys, index),
			What::Place => self.place_carried(point),
		}
	}

	fn join(&mut self, number: usize, expected: &[PathBuf], index: Option<usize>) {
		let Some((screen, fence, tab)) = self.find_tab(number) else {
			return;
		};
		let group = &self.screens[screen].fences[fence].tabs[tab].group;
		if group.desktop {
			let keys: Vec<String> = expected.iter().map(|p| p.to_string_lossy().into_owned()).collect();
			self.assign(Some(number), &keys, index);
			return;
		}
		let shown: Vec<String> = group.items.iter().map(|i| sorting::order_key(i, false)).collect();
		let names: Vec<String> = expected.iter().filter_map(|p| p.file_name()).map(|n| n.to_string_lossy().into_owned()).collect();
		let id = group.id.clone();
		if let (Some(index), Some(desk)) = (index, &mut self.desk)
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
		if full {
			self.lay_out();
		} else {
			self.sort_again(screen, fence, tab);
		}
	}

	/// 映射分区的排序变了，把现有的内容重新排一遍。
	pub(super) fn sort_again(&mut self, screen: usize, fence: usize, tab: usize) {
		let group = &self.screens[screen].fences[fence].tabs[tab].group;
		let (mut items, settings) = (group.items.clone(), self.order_of(group));
		sorting::sort(&mut items, &settings.as_ref().map_or_else(Default::default, Into::into));
		self.replace_items(screen, fence, tab, items);
	}

	/// 开始从本程序拖出这些项目，`from` 是按下鼠标的位置。
	pub(super) fn begin_drag_out(&mut self, at: At, paths: &[PathBuf], from: Point) {
		self.dragging_out = true;
		let desktop = self.origin(at).is_none();
		let Some(desk) = &mut self.desk else {
			return;
		};
		if desktop {
			let keys: Vec<String> = paths.iter().map(|p| p.to_string_lossy().into_owned()).collect();
			let fenced = members::fenced(&desk.settings.fences);
			let loose = keys.iter().all(|k| !fenced.contains(&fold(k)));
			let cells = if loose { keys.iter().filter_map(|k| Some((fold(k), *desk.cells.get(&fold(k))?))).collect() } else { Default::default() };
			desk.carried = Some(desk::Carried { keys, from, cells });
		}
		self.screens.iter_mut().for_each(|s| s.capture(true));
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
	}
}
