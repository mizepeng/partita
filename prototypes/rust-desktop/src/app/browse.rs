//! 在映射分区里进出子文件夹，打开项目，按文字筛选。规则与 WPF 版 `Views/FenceWindow.xaml.cs` 一致。

use super::edit::Purpose;
use super::*;
use crate::launch::Opening;
use crate::settings::SortField;
use crate::sorting::Order;
use crate::text::fold;

/// 子文件夹的内容读到以后接着做的事。
pub(super) struct Arrival {
	number: usize,
	/// 选中它并滚到看得见的地方，是刚才所在的文件夹。
	select: Option<PathBuf>,
}

/// 按修改时间筛选的智能分区隔这么久重新筛一次，文件不变也会过期。
pub(super) const SMART_AGAIN: f64 = 600.0;

fn same_path(a: &Path, b: &Path) -> bool {
	fold(&a.to_string_lossy()) == fold(&b.to_string_lossy())
}

impl App {
	/// 一个标签怎么排序。子文件夹里没有自己的次序，自定义按名称排，也没有置顶。
	pub(super) fn order_of(&self, tab: &Tab) -> Order<'_> {
		let Some(own) = self.desk.as_ref().and_then(|d| d.settings.fence(&tab.group.id)) else {
			return Order::default();
		};
		let order = Order { kinds: Some(&self.kinds), ..Order::from(own) };
		if tab.root.is_none() {
			return order;
		}
		Order { by: if order.by == SortField::Custom { SortField::Name } else { order.by }, pinned: &[], ..order }
	}

	/// 按一个标签的排法排好。按类型排而有的类型还不知道叫什么时，先照现在的先后，都问到了再排，见 [`App::name_kind`]。
	pub(super) fn put_in_order(&mut self, screen: usize, fence: usize, tab: usize, items: &mut [Item]) {
		let by_kind = self.order_of(&self.screens[screen].fences[fence].tabs[tab]).by == SortField::Type;
		let waiting = by_kind && self.ask_kinds(items);
		let t = &self.screens[screen].fences[fence].tabs[tab];
		if waiting {
			self.unsorted = true;
			sorting::hold(items, &t.ordered());
		} else {
			sorting::sort(items, &self.order_of(t));
		}
	}

	/// 双击或者按回车打开一个图标。文件夹在分区里进去，除非设置里选了交给资源管理器。
	pub(super) fn open(&mut self, at: At) -> Result<()> {
		let item = self.item(at);
		let Some(path) = item.path.clone() else {
			return Ok(());
		};
		let opening = self.opening(at, path.clone());
		if let Home::Fence(fence) = at.home
			&& item.folder
			&& item.file
		{
			let tabs = &self.screens[at.screen].fences[fence].tabs;
			let tab = self.screens[at.screen].fences[fence].tab();
			if tab.group.desktop {
				// 同组里正好有一个标签映射它，就切过去。
				let same = |t: &&Tab| !t.smart && t.mapped().is_some_and(|m| same_path(m, &path));
				if let (Some(found), None) = (tabs.iter().find(same), tabs.iter().filter(same).nth(1)) {
					let number = found.number;
					if found.root.is_some() || found.typed.is_some() {
						self.navigate(number, None);
					}
					let (screen, fence, tab) = self.locate(number);
					self.switch_tab(screen, fence, tab);
					self.keep_layout();
					return Ok(());
				}
			} else if !self.desk.as_ref().is_some_and(|d| d.settings.open_portal_folders_in_explorer) {
				let number = tab.number;
				self.navigate(number, Some(path));
				return Ok(());
			}
		}
		self.note_usage(&[at]);
		self.hand_over_to_explorer(vec![opening]);
		Ok(())
	}

	fn opening(&self, at: At, path: PathBuf) -> Opening {
		let (item, disk) = (self.item(at), self.disk(&path).cloned());
		Opening { disk, ..Opening::new(item.name.clone(), path, item.folder && item.file) }
	}

	/// 记下打开了桌面上的哪些图标，搜索框据此排「常用」。映射分区里的不在搜索范围内，不用记。
	fn note_usage(&mut self, all: &[At]) {
		let desktop = |at: &&At| match at.home {
			Home::Desktop => true,
			Home::Fence(fence) => self.screens[at.screen].fences[fence].tab().group.desktop,
		};
		let paths: Vec<String> = all.iter().filter(desktop).filter_map(|&at| Some(self.item(at).path.as_ref()?.to_string_lossy().into_owned())).collect();
		if let Some(desk) = &mut self.desk {
			paths.iter().for_each(|p| desk.usage.add(p));
		}
	}

	/// 打开这些图标。只有一个文件夹时可能就在分区里进去。
	pub(super) fn open_all(&mut self, all: &[At]) -> Result<()> {
		if let [only] = all {
			return self.open(*only);
		}
		let opening = all.iter().filter_map(|&at| Some(self.opening(at, self.item(at).path.clone()?))).collect();
		self.note_usage(all);
		self.hand_over_to_explorer(opening);
		Ok(())
	}

	/// 在右键菜单里选了「打开」。和双击不同，文件夹不在分区里进去，也不算常用。
	pub(super) fn open_chosen(&mut self, at: At) {
		if let Some(path) = self.item(at).path.clone() {
			self.hand_over_to_explorer(vec![Opening { chosen: true, ..self.opening(at, path) }]);
		}
	}

	/// 交给资源管理器打开。自动测试只数打开了几个，不启动任何东西。
	pub(super) fn hand_over_to_explorer(&mut self, all: Vec<Opening>) {
		self.opened += all.len();
		if !all.is_empty() {
			self.yield_to_app();
		}
		if let Some(watcher) = self.watcher.as_ref().filter(|_| !self.isolated && !all.is_empty()) {
			launch::open(all, watcher.reporter.clone());
		}
	}

	/// 在映射分区里显示另一个文件夹，空的是回到映射的那个。内容读到以前先留着原来的。
	pub(super) fn navigate(&mut self, number: usize, folder: Option<PathBuf>) {
		let Some((screen, fence, tab)) = self.find_tab(number) else {
			return;
		};
		self.field.take_if(|f| f.purpose == Purpose::Filter(number));
		let t = &mut self.screens[screen].fences[fence].tabs[tab];
		let Some(root) = t.mapped().cloned() else {
			return;
		};
		let folder = folder.filter(|f| !same_path(f, &root));
		(t.root, t.group.folder) = if folder.is_some() { (Some(root), folder) } else { (None, Some(root)) };
		t.sift(None);
		t.group.items.iter_mut().for_each(|i| i.selected = false);
		self.arriving = Some(Arrival { number, select: None });
		self.press = None;
		self.restyle_tab(number);
		self.watch_again(screen, fence, tab);
	}

	/// 返回上一级，并选中刚才所在的文件夹。
	pub(super) fn navigate_up(&mut self, number: usize) {
		let Some((screen, fence, tab)) = self.find_tab(number).filter(|_| !self.sealed(number)) else {
			return;
		};
		let t = &self.screens[screen].fences[fence].tabs[tab];
		if let (Some(_), Some(from)) = (&t.root, t.group.folder.clone()) {
			self.navigate(number, from.parent().map(Path::to_owned));
			self.arriving = Some(Arrival { number, select: Some(from) });
		}
	}

	/// 一个标签的文件夹列出来了。
	pub(super) fn listed(&mut self, number: usize, folder: &Path, entries: Vec<files::Entry>, missing: bool) {
		self.listing = true;
		let Some((screen, fence, tab)) = self.find_tab(number) else {
			return;
		};
		let t = &mut self.screens[screen].fences[fence].tabs[tab];
		// 已经去了别的文件夹。
		if t.group.folder.as_deref() != Some(folder) {
			return;
		}
		if missing && t.root.is_some() {
			// 子文件夹被删掉或者改了名。
			return self.navigate(number, None);
		}
		(t.missing, t.listed) = (missing, true);
		let entry = |e: files::Entry| Item { name: e.name, path: Some(e.path), folder: e.folder, file: true, size: e.size, modified: Some(e.modified), faint: e.hidden, ..Default::default() };
		let mut items: Vec<Item> = entries.into_iter().map(entry).collect();
		self.put_in_order(screen, fence, tab, &mut items);
		let arrival = self.arriving.take_if(|a| a.number == number);
		if arrival.is_some() {
			let f = &mut self.screens[screen].fences[fence];
			f.scrolling = None;
			f.tabs[tab].scroll = 0;
		}
		// 原来就在的文件留着图标和选中状态，图标真变了会另外送来。
		self.replace_items(screen, fence, tab, items);
		if let Some(select) = arrival.and_then(|a| a.select)
			&& self.screens[screen].fences[fence].active == tab
			&& let Some(index) = self.screens[screen].fences[fence].items().iter().position(|i| i.path.as_deref().is_some_and(|p| same_path(p, &select)))
		{
			let at = At { screen, home: Home::Fence(fence), index };
			self.select(Some(at), false);
			self.reveal(at);
		}
		self.update_hover();
	}

	/// 把分区里的一个图标滚到看得见的地方。
	pub(super) fn reveal(&mut self, at: At) {
		let Home::Fence(fence) = at.home else {
			return;
		};
		let s = &mut self.screens[at.screen];
		// 选中以后名称要展开，一起滚进来。
		self.dirty |= s.unfold(&self.painter);
		let (frame, f) = (s.frame(fence), &mut s.fences[fence]);
		let cell = f.flow.cells[at.index];
		let room = match f.open {
			Some((i, lines)) if i == at.index && frame.open_face(cell, lines).bottom > cell.bottom => {
				let open = frame.open_face(cell, lines);
				// 一屏放不下时先看名称。
				if open.height() > frame.view().height() { frame.open_name(cell, lines) } else { open }
			}
			_ => cell,
		};
		let from = f.tab().scroll;
		let to = frame.scroll_to(&f.flow, from, (room.top, room.bottom));
		f.scrolling = None;
		if to != from {
			f.tab_mut().scroll = to;
			let list = frame.list();
			self.refresh(at.screen, fence, Some(&[list]));
		}
	}

	/// 点放大镜：打开筛选框，已经开着就收起。`open` 是按下的时候它开着。
	pub(super) fn toggle_filter(&mut self, number: usize, open: bool) -> Result<()> {
		if open {
			self.sift(number, None);
			return Ok(());
		}
		self.open_filter(number)
	}

	pub(super) fn open_filter(&mut self, number: usize) -> Result<()> {
		let Some((screen, fence, tab)) = self.find_tab(number) else {
			return Ok(());
		};
		let t = &self.screens[screen].fences[fence].tabs[tab];
		if t.group.folder.is_none() || t.sealed {
			return Ok(());
		}
		let typed = t.typed.clone().unwrap_or_default();
		self.edit(number, Purpose::Filter(number), &typed)?;
		self.sift(number, Some(typed));
		Ok(())
	}

	/// 按 `typed` 筛选一个标签，空的是收起筛选框、全部显示。
	pub(super) fn sift(&mut self, number: usize, typed: Option<String>) {
		if typed.is_none() {
			self.field.take_if(|f| f.purpose == Purpose::Filter(number));
		}
		let Some((screen, fence, tab)) = self.find_tab(number) else {
			return;
		};
		let f = &mut self.screens[screen].fences[fence];
		if f.tabs[tab].sift(typed) {
			// 从头看起。
			f.scrolling = None;
			f.tabs[tab].scroll = 0;
			f.hover = None;
			(self.hover, self.press) = (None, None);
		}
		self.restyle_tab(number);
		self.update_hover();
	}

	/// 打开筛选框里选中的或者第一个匹配的。
	pub(super) fn open_match(&mut self, number: usize) -> Result<()> {
		let Some((screen, fence, _)) = self.find_tab(number) else {
			return Ok(());
		};
		let items = self.screens[screen].fences[fence].items();
		let index = items.iter().position(|i| i.selected).unwrap_or(0);
		if items.is_empty() { Ok(()) } else { self.open(At { screen, home: Home::Fence(fence), index }) }
	}

	/// 从筛选框转到图标上，没有选中的就选第一个。
	pub(super) fn focus_items(&mut self, number: usize) {
		let Some((screen, fence, _)) = self.find_tab(number) else {
			return;
		};
		let items = self.screens[screen].fences[fence].items();
		if !items.is_empty() && !items.iter().any(|i| i.selected) {
			self.select(Some(At { screen, home: Home::Fence(fence), index: 0 }), false);
		}
	}

	/// 按修改时间筛选的智能分区到点重新筛。返回下次要看的时刻。
	pub(super) fn tend_smart(&mut self) -> Option<f64> {
		let at = now();
		if self.smart_at.is_some_and(|t| at < t) {
			return self.smart_at;
		}
		let settings = &self.desk.as_ref()?.settings;
		let dated = |t: &&Tab| t.smart && settings.fence(&t.group.id).and_then(|f| f.smart.as_ref()).is_some_and(|s| s.modified_within_days.is_some());
		let due: Vec<usize> = self.tabs().filter(dated).map(|t| t.number).collect();
		let first = self.smart_at.is_none();
		self.smart_at = (!due.is_empty()).then_some(at + SMART_AGAIN);
		if !first {
			for number in due {
				let (screen, fence, tab) = self.locate(number);
				self.watch_again(screen, fence, tab);
			}
		}
		self.smart_at
	}
}
