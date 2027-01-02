//! 接管桌面：桌面助手报告的图标变成散放图标和桌面分区里的内容，用户的改动写回配置和资源管理器。
//!
//! 流程与 WPF 版 `Services/FenceManager.cs`、`Services/DesktopTakeover.cs` 一致。

use std::collections::HashMap;
use std::thread::JoinHandle;

use super::displays::seat;
use super::manage::fit;
use super::*;
use crate::disk::Disk;
use crate::badges::{Looks, Stale};
use crate::desktop::agent::{Command, Event as Told, Link};
use crate::desktop::layout::{self, Entry, Moves, Snapshot, nearest};
use crate::desktop::members::{self, Missing};
use crate::desktop::view::{self, desktop_folders};
use crate::edition::Version;
use crate::files::{KindName, Listing, Request};
use crate::content::LooseLook;
use crate::replace::held;
use crate::settings::categories::{self, Categories};
use crate::settings::store::{BackupReason, FILE_NAME, Store};
use crate::settings::switch::{Backup, Content};
use crate::skin::Theme;
use crate::settings::{AppSettings, FenceGroup, FenceSettings, FenceView, Kept, LanguagePreference, SortField};
use crate::sorting;
use crate::usage::Usage;
use crate::sponsor::{self, Supporter};
use crate::text::{self, Language, fold, switch as swap};

/// 连着改几次设置只写一次文件。
const SAVE_AFTER: f64 = 1.0;
/// 上一次还没写完时，隔多久再写。
const SAVE_RETRY: f64 = 0.1;
/// 第一次接管时图标没取完，最多等这么久就显示。
const ICONS_WAIT: f64 = 3.0;
/// 一直读不到桌面图标时，过这么久先把分区显示出来。
const SNAPSHOT_WAIT: f64 = 10.0;
/// 写回位置以后，资源管理器这么久还不报告新位置就不再等。
const MOVE_WAIT: f64 = 3.0;
/// 拖到桌面的文件，等它们全部出现的时限。
const PLACE_WAIT: f64 = 15.0;
/// 助手没了以后隔多久再启动，一直起不来就越隔越久。
const RESTART: f64 = 1.0;
const RESTART_MOST: f64 = 30.0;
/// 启动以后撑过这么久才算正常。
const STEADY: f64 = 10.0;

/// 从哪里接管，数据放在哪里。
#[derive(Clone, Debug)]
pub struct Takeover {
	pub data: PathBuf,
	pub source: view::Source,
	/// 命令行指定的界面语言，不看配置里的。
	pub language: Option<Language>,
}

#[derive(Clone, Copy, PartialEq)]
enum Phase {
	/// 还没读到桌面图标。
	Waiting,
	/// 从这时起在等图标取完。
	Loading(f64),
	/// 系统的图标已经藏起来。
	Taken,
}

/// 正从本程序拖着的桌面图标。
pub(super) struct Carried {
	pub(super) keys: Vec<String>,
	/// 按下鼠标的位置。
	pub(super) from: Point,
	/// 全是散放图标时各自的格子，松手后保持相对位置。混有分区里的就是空的。
	pub(super) cells: HashMap<String, Point>,
	/// 里面的磁盘图标。只要有一个，这一组就只能换位置和归属，不碰文件。
	pub(super) disks: Vec<Disk>,
}

pub(super) struct Desk {
	link: Option<Link>,
	source: view::Source,
	/// 第几次启动的助手。上一个助手迟到的消息不能当成这一个的。
	turn: usize,
	started: f64,
	/// 助手没了，到这个时刻再启动。
	restart: Option<f64>,
	/// 连着几次没撑住。
	stumbles: i32,
	/// 告诉过这个助手的映射文件夹，还没说过时为空。
	portals: Option<Vec<PathBuf>>,
	/// 各个图标的高亮颜色，键已经折叠过大小写。
	pub(super) marks: HashMap<String, [f32; 3]>,
	/// 真正的桌面文件夹，第一个是用户自己的。
	pub(super) folders: Vec<PathBuf>,
	store: Store,
	pub(super) settings: AppSettings,
	/// 桌面图标打开过多少次。
	pub(super) usage: Usage,
	/// 系统和字体的情况，算分区的样子时用。
	pub(super) theme: Theme,
	save_at: Option<f64>,
	/// 正在写配置的线程。
	saving: Option<JoinHandle<()>>,
	pub(super) snapshot: Option<Snapshot>,
	/// 接下来的快照不和以前的比，助手或者资源管理器重启过。
	fresh: bool,
	/// 第一次运行，还没有打过招呼。
	pub(super) first: bool,
	pub(super) language: Option<Language>,
	/// 赞助版的编号，没有激活过就没有。
	pub(super) supporter: Option<Supporter>,
	phase: Phase,
	pub(super) shown: bool,
	missing: Missing,
	/// 正在写回的图标：原来的格子、要去的格子、什么时候写的。报告新位置之前先画在要去的格子上。
	moving: HashMap<String, (Point, Point, f64)>,
	last_move: f64,
	/// 拖到桌面的文件，出现以后摆到松手的位置。
	placing: Option<(Vec<String>, Point, f64)>,
	/// 散放图标各在哪一格。
	pub(super) cells: HashMap<String, Point>,
	/// 正在飞的图标，落地之前不在原处也不在落点画。
	pub(super) away: HashSet<String>,
	/// 归入了分区、还没起飞的图标，和它在桌面上原来的格子，起飞之前仍画在那里。
	pub(super) departing: HashMap<String, Point>,
	/// 取到的图标，键是项目和边长。
	pub(super) icons: HashMap<(String, i32), usize>,
	/// 已经要求过、还没取到的图标。
	pub(super) asked: HashSet<(String, i32)>,
	pub(super) carried: Option<Carried>,
	/// 本程序刚改过名的，资源管理器的列表可能还没跟上。
	pub(super) renames: Vec<layout::Renamed>,
	/// 用户在系统里关掉了「显示桌面图标」。
	pub(super) icons_off: bool,
	/// 缩放比例变了，系统的列表露出来重排，排好之前不画散放图标。
	pub(super) relaying: bool,
}

impl Desk {
	pub(super) fn new(takeover: &Takeover) -> Result<Self> {
		let failed = |error: std::io::Error| Error::new(HRESULT(0x8000_4005_u32 as i32), error.to_string());
		let store = Store::new(&takeover.data).map_err(failed)?;
		let (mut settings, first) = store.load();
		if !first {
			// 自己装安装包从经典版换过来的，要赶在第一次保存之前。
			store.keep_on_arrival(settings.last_run_version.as_deref());
		}
		text::set_language(takeover.language.unwrap_or_else(|| match settings.language {
			LanguagePreference::FollowSystem => text::system_language(),
			LanguagePreference::Chinese => Language::Chinese,
			LanguagePreference::English => Language::English,
		}));
		let changed = settings.normalize_groups() | super::locks::drop_dead_locks(&mut settings) | super::marks::prune(&mut settings.highlights, files::exists) | categories::catch_up(&mut settings, &store, first);
		log(format_args!("配置在 {}{}，{} 个分区，{} 组标签", store.folder().display(), if first { "，第一次运行" } else { "" }, settings.fences.len(), settings.groups.len()));
		let folders = match &takeover.source {
			view::Source::Explorer => desktop_folders(),
			view::Source::StandIn(bridge) => vec![bridge.with_extension("")],
		};
		let usage = Usage::load(store.folder());
		let supporter = sponsor::current(store.folder(), matches!(takeover.source, view::Source::StandIn(_)));
		Ok(Self {
			link: None,
			source: takeover.source.clone(),
			turn: 0,
			started: 0.0,
			restart: Some(0.0),
			stumbles: 0,
			portals: None,
			marks: super::marks::read(&settings.highlights),
			folders,
			store,
			settings,
			theme: Theme::default(),
			save_at: (changed || first).then_some(0.0),
			saving: None,
			snapshot: None,
			fresh: true,
			first,
			language: takeover.language,
			supporter,
			usage,
			phase: Phase::Waiting,
			shown: false,
			missing: Missing::default(),
			moving: HashMap::new(),
			last_move: 0.0,
			placing: None,
			cells: HashMap::new(),
			away: HashSet::new(),
			departing: HashMap::new(),
			icons: HashMap::new(),
			asked: HashSet::new(),
			carried: None,
			renames: Vec::new(),
			icons_off: false,
			relaying: false,
		})
	}

	pub(super) fn send(&mut self, command: &Command) {
		if let Some(link) = &mut self.link {
			link.send(command);
		}
	}

	pub(super) fn store_folder(&self) -> &Path {
		self.store.folder()
	}

	pub(super) fn process(&self) -> Option<HANDLE> {
		self.link.as_ref().map(Link::process)
	}

	/// 启动过几次助手。
	pub(super) const fn turns(&self) -> usize {
		self.turn
	}

	/// 助手连着，读过它的图标，系统的图标已经藏起来。
	pub(super) fn settled(&self) -> bool {
		self.link.is_some() && !self.fresh && self.phase == Phase::Taken
	}

	/// 现有几份备份。
	pub(super) fn backups(&self) -> usize {
		self.store.backups().len()
	}

	/// 最近一份备份是为什么做的，检查用。
	pub(super) fn last_backup(&self) -> Option<BackupReason> {
		self.store.backups().first().map(|b| b.reason)
	}

	pub(super) fn back_up(&self, reason: BackupReason) -> std::io::Result<()> {
		self.store.back_up(&self.settings, reason)
	}

	/// 换版本之前存好手里现在的设置，再整套备份。存不进去就不备份也不换：换过去的那一版读的是磁盘上的，会少了最近的改动。
	/// 返回的错误是给用户看的。
	pub(super) fn back_up_switch(&mut self, to: Version) -> std::result::Result<Backup, String> {
		self.settings.forget_changed();
		self.wait_saving();
		if let Err(error) = self.store.save_for_switch(&self.settings) {
			log(format_args!("换版本之前存不了设置，不换：{error}"));
			let file = self.store.folder().join(FILE_NAME).display().to_string();
			return Err(swap::settings_unsaved(&file, (!held(&error)).then(|| text::reason(&error)).as_deref()));
		}
		self.save_at = None;
		let settings = self.settings.to_json().map_err(std::io::Error::from);
		settings.and_then(|settings| self.store.back_up_switch(settings.as_bytes(), Version::own(), to)).map_err(|error| swap::backup_failed(&text::reason(&error)))
	}

	/// 换成一份换版本前的备份，别的文件也放回去，手里的不动，等重启以后读新的。
	pub(super) fn restore_switch(&mut self, content: &Content) -> std::io::Result<()> {
		self.replace(&content.settings)?;
		// 打开次数在记下的时候才写，接着马上重启，不会再写了。
		content.restore_others(&self.store);
		Ok(())
	}

	/// 快捷方式分类表，和配置放在一起。
	pub(super) fn categories(&self) -> Categories {
		Categories::new(&self.store)
	}

	/// 重新看激活过没有。`test` 是在隔离桌面上。
	pub(super) fn read_supporter(&mut self, test: bool) {
		self.supporter = sponsor::current(self.store.folder(), test);
		if let Some(s) = self.supporter {
			log(format_args!("赞助版：密钥 {}，批次 {}，第 {} 号", s.key, s.batch, s.serial));
		}
	}

	pub(super) fn save_soon(&mut self) {
		self.save_at.get_or_insert(now() + SAVE_AFTER);
	}

	/// 刷到磁盘常常要四五毫秒，比 240 Hz 的一次刷新还长，所以另开一个线程写。上一次还没写完就晚一点再写。
	fn save(&mut self) {
		if self.saving.as_ref().is_some_and(|s| !s.is_finished()) {
			self.save_at = Some(now() + SAVE_RETRY);
			return;
		}
		self.save_at = None;
		self.settings.forget_changed();
		let (store, settings) = (self.store.clone(), self.settings.clone());
		let started = std::thread::Builder::new().name("保存配置".to_owned()).spawn(move || write(&store, &settings));
		match started {
			Ok(thread) => self.saving = Some(thread),
			Err(error) => {
				log(format_args!("开不了保存配置的线程，直接写：{error}"));
				write(&self.store, &self.settings);
			}
		}
	}

	/// 等正在写的写完，还没写的当场写掉。退出之前用。
	fn finish_saving(&mut self) {
		self.wait_saving();
		if self.save_at.take().is_some() {
			write(&self.store, &self.settings);
		}
	}

	fn wait_saving(&mut self) {
		if let Some(thread) = self.saving.take()
			&& thread.join().is_err()
		{
			log("保存配置的线程出错退出");
		}
	}

	/// 直接换掉存着的配置，手里的不动，等重启以后读新的。
	///
	/// 上次运行的版本保持现在的：备份里记的是那时的，照搬会误报「已更新」或者「已换成 Rust 版」。
	pub(super) fn replace(&mut self, settings: &AppSettings) -> std::io::Result<()> {
		// 先等旧的写完，免得它后写完，把新的盖掉。
		self.wait_saving();
		let mut settings = settings.clone();
		settings.last_run_version.clone_from(&self.settings.last_run_version);
		self.store.save(&settings)?;
		self.save_at = None;
		Ok(())
	}

	/// 映射分区正显示的文件夹和上次说的不一样时告诉助手，它要一个一个登记，才收得全里面的角标变化。
	fn tell_portals<'a>(&mut self, folders: impl Iterator<Item = &'a PathBuf> + Clone) {
		if self.link.is_none() || self.portals.as_ref().is_some_and(|told| told.iter().eq(folders.clone())) {
			return;
		}
		let folders: Vec<PathBuf> = folders.cloned().collect();
		self.send(&Command::Portals(folders.clone()));
		self.portals = Some(folders);
	}

	fn start_link(&mut self, reporter: &files::Reporter) {
		self.turn += 1;
		(self.started, self.fresh, self.portals) = (now(), true, None);
		let (reporter, turn) = (reporter.clone(), self.turn);
		let report = move |event| _ = reporter.send(Update::Desktop(turn, event));
		match Link::start(&self.source, report) {
			Ok(link) => {
				self.link = Some(link);
				crate::trial::entrust(true);
			}
			Err(error) => {
				log(format_args!("启动桌面助手失败：{error}"));
				self.stumble();
			}
		}
	}

	fn stumble(&mut self) {
		(self.link, self.relaying) = (None, false);
		crate::trial::entrust(false);
		self.stumbles = if now() - self.started < STEADY { self.stumbles + 1 } else { 0 };
		self.restart = Some(now() + (RESTART * f64::from(1 << self.stumbles.min(5))).min(RESTART_MOST));
	}

	/// 桌面图标的一格换成资源管理器的位置写回去。
	fn write_back(&mut self, monitors: &[layout::Monitor], moves: Moves) {
		let Some(snapshot) = self.snapshot.as_ref().filter(|_| !moves.is_empty()) else {
			return;
		};
		let points = moves.cells.iter().map(|&c| snapshot.position(monitors, c)).collect();
		self.last_move = now();
		self.send(&Command::Move { keys: moves.keys, points });
	}

	/// 写回，并且在资源管理器报告新位置之前先画在要去的格子上。
	fn move_and_settle(&mut self, monitors: &[layout::Monitor], moves: Moves) {
		// 自动排列时由资源管理器决定次序，写回的位置只用来表示先后。
		if let Some(snapshot) = self.snapshot.as_ref().filter(|s| !s.auto_arrange) {
			for (key, &to) in moves.keys.iter().zip(&moves.cells) {
				if let Some(entry) = snapshot.find(key) {
					self.moving.insert(fold(key), (snapshot.cell(monitors, entry.at), to, now()));
				}
			}
		}
		self.write_back(monitors, moves);
	}

	/// 资源管理器报告了新位置，或者等得太久，就不再替它决定画在哪里。
	fn settle(&mut self, monitors: &[layout::Monitor]) {
		let Some(snapshot) = &self.snapshot else {
			return;
		};
		self.moving.retain(|key, (from, to, since)| {
			let Some(entry) = snapshot.find(key) else {
				return false;
			};
			let cell = snapshot.cell(monitors, entry.at);
			if cell != *from {
				if cell != *to {
					log(format_args!("资源管理器把 {} 摆到了 {cell:?}，不是要去的 {to:?}", entry.name));
				}
				return false;
			}
			let waiting = now() - *since < MOVE_WAIT;
			if !waiting && from != to {
				log(format_args!("资源管理器没有把 {} 从 {from:?} 挪到 {to:?}", entry.name));
			}
			waiting
		});
	}

	/// 一个项目在分区或者桌面上的样子，图标的边长是 `size`。
	fn item(&self, entry: &Entry, size: i32) -> Item {
		let (key, away) = (fold(&entry.key), self.away.contains(&fold(&entry.key)));
		Item {
			name: entry.name.clone(),
			path: Some(PathBuf::from(&entry.key)),
			mark: self.marks.get(&key).copied(),
			veil: if away { 1.0 } else { 0.0 },
			icon: self.icons.get(&(key, size)).copied(),
			folder: entry.folder,
			file: entry.file,
			faint: entry.hidden,
			away,
			..Default::default()
		}
	}

	/// 桌面分区的内容，还没有排。
	fn contents(&self, fence: &FenceSettings, size: i32) -> Vec<Item> {
		let Some(snapshot) = &self.snapshot else {
			return Vec::new();
		};
		let mut seen = HashSet::new();
		let mut items: Vec<Item> = fence.members.iter().filter(|m| seen.insert(fold(m))).filter_map(|m| snapshot.find(m)).map(|e| self.item(e, size)).collect();
		if matches!(fence.sort_by, SortField::Size | SortField::Modified) {
			for item in items.iter_mut().filter(|i| i.file) {
				// 只看它自己，链接指向的地方不管。
				if let Some(data) = item.path.as_ref().and_then(|p| std::fs::symlink_metadata(p).ok()) {
					(item.size, item.modified) = (if item.folder { 0 } else { data.len() }, data.modified().ok());
				}
			}
		}
		items
	}
}

/// 按配置建分区，每个显示器一组。标签组按当前标签的位置，`number` 从 0 起依次编号。
pub(super) fn plans(theme: &Theme, settings: &AppSettings, monitors: &[Monitor]) -> Vec<Vec<Plan>> {
	let mut plans: Vec<Vec<Plan>> = monitors.iter().map(|_| Vec::new()).collect();
	let mut numbers = 0..;
	let grouped: HashSet<&String> = settings.groups.iter().flat_map(|g| &g.members).collect();
	let single = settings.fences.iter().filter(|f| !grouped.contains(&f.id)).map(|f| (vec![f], 0));
	let tabbed = settings.groups.iter().filter_map(|g| {
		let tabs: Vec<&FenceSettings> = g.members.iter().filter_map(|id| settings.fence(id)).collect();
		let active = tabs.iter().position(|f| f.id == g.active)?;
		Some((tabs, active))
	});
	for (fences, active) in single.chain(tabbed) {
		let shown = fences[active];
		let tab = |f: &&FenceSettings| tab_of(theme, settings, f, numbers.next().expect("编号用不完"));
		let mut plan = Plan { tabs: fences.iter().map(tab).collect(), active, bounds: shown.bounds(), rolled_up: shown.rolled_up, locked: shown.locked };
		let near = nearest(monitors, plan.bounds.middle()).map_or(1.0, |m| m.scale);
		let (screen, bounds) = seat(plan.bounds, plan.settled(&Metrics::new(near)), monitors);
		plan.bounds = bounds;
		plans[screen].push(plan);
	}
	plans
}

/// 一个分区的标签，内容还没有读进来。
pub(super) fn tab_of(theme: &Theme, settings: &AppSettings, fence: &FenceSettings, number: usize) -> Tab {
	let mut tab = Tab::new(number, group_of(fence), Style::default());
	fit(theme, settings, fence, &mut tab);
	tab
}

/// 一个分区的内容，图标还没有读进来。
pub(super) fn group_of(fence: &FenceSettings) -> Group {
	Group { id: fence.id.clone(), title: fence.title.clone(), folder: fence.is_portal.then(|| PathBuf::from(&fence.folder_path)), desktop: !fence.is_portal, items: Vec::new() }
}

impl App {
	pub(super) fn monitors(&self) -> Vec<layout::Monitor> {
		self.screens.iter().map(|s| layout::Monitor { area: s.area, work: s.work, scale: s.metrics.scale }).collect()
	}

	/// 桌面助手说了一句话，空的是它没了。
	pub(super) fn told(&mut self, turn: usize, event: Option<Told>) {
		let monitors = self.monitors();
		let Some(desk) = self.desk.as_mut().filter(|d| d.turn == turn) else {
			return;
		};
		match event {
			None => {
				log("桌面助手已经退出，稍后重新启动");
				desk.stumble();
			}
			Some(Told::Snapshot(snapshot)) => self.take_snapshot(snapshot, &monitors),
			Some(Told::Replaced) => {
				desk.fresh = true;
				// 新的资源管理器里要重新认，旧的不能再用。
				desk.snapshot.iter_mut().flat_map(|s| &mut s.items).for_each(|e| e.disk = None);
			}
			Some(Told::Settings { icons_off }) => {
				desk.icons_off = icons_off;
				self.show_loose();
			}
			Some(Told::Renamed { from, to }) => self.renamed(&from.to_string_lossy(), &to.to_string_lossy()),
			Some(Told::Touched(paths)) => {
				let touched: HashSet<String> = paths.iter().map(|p| fold(&p.to_string_lossy())).collect();
				// 先留着旧图标，新的取到了再换。
				let again: Vec<(String, i32)> = desk.icons.keys().filter(|(key, _)| touched.contains(key)).cloned().collect();
				self.ask_icons(again);
			}
			Some(Told::Stale(stale)) => self.renew_icons(&stale),
			Some(Told::Relaid) => {
				desk.relaying = false;
				self.show_loose();
			}
			// 资源管理器的桌面藏起来了，它自己的输入框看不见，比如用桌面菜单新建文件夹之后。
			Some(Told::Renaming(key)) => self.rename_soon(PathBuf::from(key)),
		}
	}

	/// 桌面上的文件改了名，在分区里留在原来的位置。
	pub(super) fn renamed(&mut self, from: &str, to: &str) {
		self.rename_highlight(from, to);
		if let Some(desk) = &mut self.desk {
			desk.usage.rename(from, to);
			if members::rename(&mut desk.settings.fences, from, to) {
				desk.save_soon();
			}
			let moved: Vec<((String, i32), usize)> = desk.icons.extract_if(|key, _| key.0 == fold(from)).collect();
			desk.icons.extend(moved.into_iter().map(|((_, size), place)| ((fold(to), size), place)));
		}
	}

	fn take_snapshot(&mut self, mut snapshot: Snapshot, monitors: &[layout::Monitor]) {
		let blocked = self.fence_bounds();
		let Some(desk) = &mut self.desk else {
			return;
		};
		let at = now();
		snapshot.catch_up(&mut desk.renames, at);
		let (last, fresh) = (desk.snapshot.replace(snapshot), std::mem::take(&mut desk.fresh));
		let before = last.as_ref().filter(|_| !fresh);
		let current = desk.snapshot.as_ref().expect("刚放进去");
		// 回收站空了或者满了，图标要换。
		let changed: Vec<String> = current.items.iter().filter(|e| e.icon.is_some() && before.and_then(|b| b.find(&e.key)).is_some_and(|b| b.icon != e.icon)).map(|e| fold(&e.key)).collect();
		let again: Vec<(String, i32)> = desk.icons.keys().filter(|(key, _)| changed.contains(key)).cloned().collect();
		if desk.missing.tidy(&mut desk.settings.fences, current, &desk.folders, at, files::exists) {
			desk.save_at.get_or_insert(at + SAVE_AFTER);
		}
		desk.settle(monitors);
		let fenced = members::fenced(&desk.settings.fences);
		let current = desk.snapshot.as_ref().expect("刚放进去");
		let moves = before.and_then(|before| {
			// 刚写回去的位置不能当成用户排了序。
			let quiet = before.auto_arrange || at - desk.last_move >= MOVE_WAIT;
			let sorted = if quiet { current.arrange_around(before, monitors, &fenced, &blocked) } else { None };
			sorted.or_else(|| {
				let known: HashSet<String> = before.items.iter().map(|e| fold(&e.key)).collect();
				let placing: HashSet<String> = desk.placing.iter().flat_map(|p| &p.0).map(|k| fold(k)).collect();
				let new = |key: &String| !known.contains(key) && !fenced.contains(key) && !placing.contains(key);
				let new: Vec<usize> = (0..current.items.len()).filter(|&i| new(&fold(&current.items[i].key))).collect();
				(!new.is_empty()).then(|| current.move_out(monitors, &new, &blocked))
			})
		});
		let (mut arrived, mut finished) = (Vec::new(), false);
		if let Some(before) = before {
			let (old, new) = (before.items.iter().map(|e| fold(&e.key)).collect::<HashSet<_>>(), current.items.iter().map(|e| fold(&e.key)).collect::<HashSet<_>>());
			arrived.extend(current.items.iter().filter(|e| e.file && !old.contains(&fold(&e.key))).map(|e| e.key.clone()));
			finished = old.iter().any(|key| !new.contains(key) && super::organize::downloading(Path::new(key)));
		}
		if let Some(moves) = moves.filter(|m| !m.is_empty()) {
			log(format_args!("挪开被分区挡住的 {} 个图标", moves.keys.len()));
			desk.move_and_settle(monitors, moves);
		}
		if desk.phase == Phase::Waiting {
			desk.phase = Phase::Loading(at);
			log(format_args!("读到 {} 个桌面图标，{}自动排列", current_len(desk), if desk.snapshot.as_ref().is_some_and(|s| s.auto_arrange) { "" } else { "没有" }));
		} else if fresh && desk.phase == Phase::Taken {
			desk.send(&Command::Hide);
		}
		self.place_dropped(monitors);
		self.arrived(arrived, finished);
		self.lay_out();
		self.ask_icons(again);
	}

	/// 拖到桌面的文件全部出现以后，摆到松手的位置。
	fn place_dropped(&mut self, monitors: &[layout::Monitor]) {
		let Some(desk) = &mut self.desk else {
			return;
		};
		let Some((keys, cursor, until)) = &desk.placing else {
			return;
		};
		let snapshot = desk.snapshot.as_ref().expect("有快照才会来");
		let ready = keys.iter().all(|k| snapshot.find(k).is_some());
		if ready {
			let dragged: Vec<(String, Option<Point>)> = keys.iter().map(|k| (k.clone(), None)).collect();
			let moves = snapshot.drop_at(monitors, &dragged, Point { x: 0, y: 0 }, *cursor, &members::fenced(&desk.settings.fences));
			desk.placing = None;
			desk.move_and_settle(monitors, moves);
		} else if now() > *until {
			desk.placing = None;
		}
	}

	/// 分区各占屏幕的哪一块，正在卷起或展开的按做完以后算。
	pub(super) fn fence_bounds(&self) -> Vec<Rect> {
		self.screens.iter().flat_map(|s| s.fences.iter().map(|f| f.settled(&s.metrics))).collect()
	}

	/// 按最新的桌面图标、分区成员和分区位置，重新排好散放图标和桌面分区的内容。只重画变了的。
	pub(super) fn lay_out(&mut self) {
		let (monitors, blocked) = (self.monitors(), self.fence_bounds());
		let Some(desk) = &mut self.desk else {
			return;
		};
		let Some(snapshot) = &desk.snapshot else {
			return;
		};
		let fenced = members::fenced(&desk.settings.fences);
		let loose: Vec<usize> = (0..snapshot.items.len()).filter(|&i| !fenced.contains(&fold(&snapshot.items[i].key))).collect();
		let mut each: Vec<Vec<(Item, Point)>> = self.screens.iter().map(|_| Vec::new()).collect();
		let looks: Vec<LooseLook> = monitors.iter().map(|m| self.painter.loose_look(snapshot.spacing, snapshot.icon_size, m.scale)).collect();
		let mut cells = HashMap::new();
		// 间距比图标大不少，按格子中间偏上的一点看它在哪个显示器上。
		let screen_of = |cell: Point| {
			let probe = Point { x: cell.x + snapshot.spacing.x / 2, y: cell.y + snapshot.spacing.y / 4 };
			nearest(&monitors, probe).and_then(|m| monitors.iter().position(|o| o == m)).unwrap_or(0)
		};
		for (index, cell) in snapshot.arrange(&monitors, &loose, &blocked) {
			let entry = &snapshot.items[index];
			let key = fold(&entry.key);
			let cell = if snapshot.auto_arrange { cell } else { desk.moving.get(&key).map_or(cell, |m| m.1) };
			let screen = screen_of(cell);
			each[screen].push((Item { dim: self.cut.contains(&key), ..desk.item(entry, looks[screen].icon) }, cell));
			cells.insert(key, cell);
		}
		for (entry, &cell) in snapshot.items.iter().filter_map(|e| Some((e, desk.departing.get(&fold(&e.key))?))) {
			let screen = screen_of(cell);
			each[screen].push((Item { away: false, ..desk.item(entry, looks[screen].icon) }, cell));
		}
		desk.cells = cells;
		let mut wanted: Vec<(String, i32)> = Vec::new();
		let covered = privacy::mask(&desk.settings, privacy::Area::DesktopIcons, desk.theme.active);
		for ((screen, items), look) in self.screens.iter_mut().zip(each).zip(looks) {
			screen.loose.set_mask(covered);
			screen.loose.set(&self.painter, look, items);
			wanted.extend(screen.loose.icons().iter().filter(|i| i.item.icon.is_none()).map(|i| (key_of(&i.item), look.icon)));
		}
		let mut again = Vec::new();
		for (s, screen) in self.screens.iter_mut().enumerate() {
			for f in 0..screen.fences.len() {
				for (t, tab) in screen.fences[f].tabs.iter().enumerate().filter(|(_, t)| t.group.desktop) {
					let size = icon_size(screen, tab);
					let items = desk.settings.fence(&tab.group.id).map_or(Vec::new(), |f| desk.contents(f, size));
					again.push((s, f, t, size, items));
				}
			}
		}
		for (s, f, t, size, mut items) in again {
			self.put_in_order(s, f, t, &mut items);
			wanted.extend(items.iter().filter(|i| i.icon.is_none()).map(|i| (key_of(i), size)));
			self.replace_items(s, f, t, items);
		}
		self.ask_icons(wanted.into_iter().filter(|w| self.desk.as_ref().is_some_and(|d| !d.asked.contains(w))).collect());
		self.dirty = true;
		self.update_hover();
	}

	/// 换掉一个标签的内容，原来就在的留着选中状态和图标。没有变化就不重画。
	pub(super) fn replace_items(&mut self, screen: usize, fence: usize, tab: usize, mut items: Vec<Item>) {
		self.fill_kinds(self.screens[screen].fences[fence].tabs[tab].style, &mut items);
		let marks = self.desk.as_ref().map(|d| &d.marks).filter(|m| !m.is_empty());
		for item in &mut items {
			item.dim = self.is_cut(item);
			item.mark = marks.and_then(|m| m.get(&key_of(item))).copied();
		}
		self.fill_places(&self.screens[screen].fences[fence].tabs[tab], &mut items);
		let s = &mut self.screens[screen];
		let f = &mut s.fences[fence];
		let active = f.active;
		let t = &mut f.tabs[tab];
		let listed = std::mem::replace(&mut t.listed, true);
		let mut unchanged = false;
		let mut old = t.take();
		let same = |a: &Item, b: &Item| a.path == b.path && a.name == b.name && a.icon == b.icon && a.away == b.away && a.dim == b.dim && a.place == b.place && a.mark == b.mark;
		if old.len() == items.len() && old.iter().zip(&items).all(|(a, b)| a.path == b.path) {
			items.iter_mut().zip(&old).for_each(|(new, old)| {
				(new.icon, new.selected, new.turn, new.editing, new.aimed, new.veil) = (new.icon.or(old.icon), old.selected, old.turn, old.editing, old.aimed, new.veil.max(old.veil));
				if new.name == old.name {
					new.lines = old.lines;
				}
			});
			unchanged = listed && old.iter().zip(&items).all(|(a, b)| same(a, b));
		} else {
			for item in &mut items {
				if let Some(before) = old.iter().position(|o| o.path == item.path).map(|i| old.swap_remove(i)) {
					(item.icon, item.selected, item.turn, item.editing, item.aimed, item.veil) = (item.icon.or(before.icon), before.selected, before.turn, before.editing, before.aimed, item.veil.max(before.veil));
					if item.name == before.name {
						item.lines = before.lines;
					}
				}
			}
		}
		t.put(items);
		// 不显示的标签没有画面，切过去时再画。
		if unchanged || tab != active {
			return;
		}
		f.hover = None;
		if matches!(self.hover, Some(Under::Part(s, f, _) | Under::Item(At { screen: s, home: Home::Fence(f), .. })) if (s, f) == (screen, fence)) {
			self.hover = None;
		}
		self.screens[screen].reflow(&self.painter, fence);
		self.dirty = true;
	}

	/// 自由摆放时各个图标记在第几列第几行。
	fn fill_places(&self, tab: &Tab, items: &mut [Item]) {
		let cells = self.settings_of(tab.number).map_or(&[][..], |own| &own.free_cells);
		let known = sorting::cells_of(cells, items.iter().map(|i| sorting::order_key(i, tab.group.desktop)));
		for item in items {
			item.place = if known.is_empty() { None } else { known.get(&fold(&sorting::order_key(item, tab.group.desktop))).copied() };
		}
	}

	/// 记下的格子变了，重新排一个标签的内容。
	pub(super) fn recall_cells(&mut self, number: usize) {
		let Some((screen, fence, tab)) = self.find_tab(number) else {
			return;
		};
		let mut items = self.screens[screen].fences[fence].tabs[tab].group.items.clone();
		self.fill_places(&self.screens[screen].fences[fence].tabs[tab], &mut items);
		let f = &mut self.screens[screen].fences[fence];
		f.tabs[tab].group.items = items;
		if f.active == tab {
			self.screens[screen].reflow(&self.painter, fence);
			self.dirty = true;
			self.update_hover();
		}
	}

	/// 映射文件夹里的这些文件已经没了，格子也给了别的图标，不再记着。
	pub(super) fn release_cells(&mut self, number: usize, folder: &Path, gone: &[String]) {
		let current = self.find_tab(number).is_some_and(|(screen, fence, tab)| self.screens[screen].fences[fence].tabs[tab].group.folder.as_deref() == Some(folder));
		if current {
			log(format_args!("自由摆放：清掉 {} 条文件已经没了、格子也给了别的图标的记录", gone.len()));
			self.change_settings(number, false, |own| {
				let displaced = sorting::displaced(&own.free_cells);
				let lost = |key: &str| [gone, &displaced].into_iter().all(|keys| keys.iter().any(|k| text::same(k, key)));
				own.free_cells.retain(|c| !lost(&c.key));
			});
		}
	}

	/// 自由摆放时把这些图标挪到 `cell`。桌面分区的键是完整路径，映射分区的是文件名。
	pub(super) fn move_to_cell(&mut self, number: usize, keys: &[String], cell: (i32, i32)) {
		let Some((screen, fence, tab)) = self.find_tab(number) else {
			return;
		};
		let s = &self.screens[screen];
		let (f, frame) = (&s.fences[fence], s.frame(fence));
		if f.active != tab {
			return;
		}
		let group = &f.tabs[tab].group;
		let (width, height) = frame.free_cell(group.items.iter().map(|i| i.lines));
		let shown: Vec<(String, (i32, i32))> = group.items.iter().zip(&f.flow.cells).map(|(i, c)| (sorting::order_key(i, group.desktop), (c.left / width, c.top / height))).collect();
		let (id, folder, columns) = (group.id.clone(), group.folder.clone(), frame.icon_columns() as i32);
		if let Some(desk) = &mut self.desk
			&& let Some(own) = desk.settings.fences.iter_mut().find(|f| f.id == id)
		{
			own.free_cells = sorting::move_to_cell(&own.free_cells, &shown, keys, cell, columns);
			// 文件可能在网络位置上，让后台去看还在不在。桌面分区的跟着成员走，见 `Missing::tidy`。
			let names = sorting::displaced(&own.free_cells);
			desk.save_soon();
			if let (Some(folder), Some(watcher)) = (folder, &mut self.watcher)
				&& !names.is_empty()
			{
				watcher.ask(Request::Lost { group: number, folder, names });
			}
		}
	}

	/// 详细信息视图里填上类型的名称，没问过的去问。
	fn fill_kinds(&mut self, style: Style, items: &mut [Item]) {
		if style.view != FenceView::Details {
			return;
		}
		self.ask_kinds(items);
		for item in items.iter_mut().filter(|i| i.file) {
			let name = self.kinds.get(&files::kind_key(item.path.as_deref().unwrap_or(Path::new("")), item.folder));
			item.kind = name.and_then(Option::as_ref).map_or_else(String::new, |n| n.text.clone());
		}
	}

	/// 去问这些项目里还不知道的类型叫什么，返回有没有在等的。
	pub(super) fn ask_kinds(&mut self, items: &[Item]) -> bool {
		let Some(watcher) = &mut self.watcher else {
			return false;
		};
		let (mut unknown, mut waiting) = (Vec::new(), false);
		for item in items.iter().filter(|i| i.file) {
			let key = files::kind_key(item.path.as_deref().unwrap_or(Path::new("")), item.folder);
			match self.kinds.get(&key) {
				Some(name) => waiting |= name.is_none(),
				None => {
					self.kinds.insert(key.clone(), None);
					unknown.push(key);
				}
			}
		}
		waiting |= !unknown.is_empty();
		if !unknown.is_empty() {
			watcher.ask(Request::Kinds(unknown));
		}
		waiting
	}

	/// 问到了一种类型的名称。
	pub(super) fn name_kind(&mut self, key: String, name: KindName) {
		let mut changed = Vec::new();
		for (s, screen) in self.screens.iter_mut().enumerate() {
			for (f, fence) in screen.fences.iter_mut().enumerate() {
				let active = fence.active;
				for (t, tab) in fence.tabs.iter_mut().enumerate().filter(|(_, t)| t.style.view == FenceView::Details) {
					let mut found = false;
					for item in tab.all_mut().filter(|i| i.file && files::kind_key(i.path.as_deref().unwrap_or(Path::new("")), i.folder) == key) {
						item.kind.clone_from(&name.text);
						found = true;
					}
					if found && t == active {
						changed.push((s, f));
					}
				}
			}
		}
		self.kinds.insert(key, Some(name));
		self.tips.learn();
		for (screen, fence) in changed {
			self.refresh(screen, fence, None);
		}
		// 一次问好几种的，都答了再排，图标只动一次。
		if self.unsorted && self.kinds.values().all(Option::is_some) {
			self.unsorted = false;
			let tabs = self.screens.iter().flat_map(|s| &s.fences).flat_map(|f| &f.tabs);
			let (desktop, folders): (Vec<&Tab>, Vec<&Tab>) = tabs.filter(|t| self.order_of(t).by == SortField::Type).partition(|t| t.group.desktop);
			let (desktop, folders): (bool, Vec<usize>) = (!desktop.is_empty(), folders.iter().map(|t| t.number).collect());
			if desktop {
				self.lay_out();
			}
			folders.into_iter().for_each(|number| self.sort_again(number));
		}
	}

	/// 请后台线程取这些桌面项目的图标，每项是键和边长。
	fn ask_icons(&mut self, wanted: Vec<(String, i32)>) {
		let (Some(desk), Some(watcher)) = (&mut self.desk, &mut self.watcher) else {
			return;
		};
		let Some(snapshot) = &desk.snapshot else {
			return;
		};
		let mut sizes: Vec<i32> = wanted.iter().map(|w| w.1).collect();
		sizes.sort_unstable();
		sizes.dedup();
		for size in sizes {
			let mut items = Vec::new();
			for (key, _) in wanted.iter().filter(|w| w.1 == size) {
				if let Some(entry) = snapshot.find(key) {
					items.push((PathBuf::from(&entry.key), entry.folder && entry.file));
					desk.asked.insert((key.clone(), size));
				}
			}
			if !items.is_empty() {
				watcher.ask(Request::Icons { size, items });
			}
		}
	}

	/// 这些图标重新取，取到以前仍显示旧的。
	pub(super) fn renew_icons(&mut self, stale: &Stale) {
		if let Some(watcher) = &mut self.watcher {
			watcher.ask(Request::Again(stale.clone()));
		}
		let again = self.desk.as_ref().map_or(Vec::new(), |d| d.icons.keys().filter(|(key, _)| stale.holds(key)).cloned().collect());
		self.ask_icons(again);
	}

	/// 图标怎么取的设置变了，全部重取。
	pub(super) fn renew_looks(&mut self) {
		let Some(looks) = self.desk.as_ref().map(|d| Looks::from(&d.settings)) else {
			return;
		};
		if let Some(watcher) = &mut self.watcher {
			watcher.ask(Request::Looks(looks));
		}
		let all = self.desk.as_ref().map_or(Vec::new(), |d| d.icons.keys().cloned().collect());
		self.ask_icons(all);
	}

	/// 桌面项目的图标取到了，散放的和分区里的都换上。
	pub(super) fn desk_icon(&mut self, path: &Path, size: i32, place: usize) {
		let key = fold(&path.to_string_lossy());
		let Some(desk) = &mut self.desk else {
			return;
		};
		desk.asked.remove(&(key.clone(), size));
		desk.icons.insert((key.clone(), size), place);
		let mut cells = Vec::new();
		for (s, screen) in self.screens.iter_mut().enumerate() {
			if screen.loose.look().icon == size
				&& let Some(index) = screen.loose.icons().iter().position(|i| key_of(&i.item) == key)
			{
				screen.loose.set_icon(index, place);
				self.dirty = true;
			}
			for f in 0..screen.fences.len() {
				let active = screen.fences[f].active;
				for t in 0..screen.fences[f].tabs.len() {
					let tab = &screen.fences[f].tabs[t];
					if !tab.group.desktop || icon_size(screen, tab) != size {
						continue;
					}
					let tab = &mut screen.fences[f].tabs[t];
					if let Some(index) = tab.group.items.iter().position(|i| key_of(i) == key)
						&& tab.group.items[index].icon.replace(place) != Some(place)
						&& t == active
					{
						cells.push((s, f, index));
					}
				}
			}
		}
		for (screen, fence, index) in cells {
			let cell = self.cell(screen, fence, index);
			self.refresh(screen, fence, Some(&[cell]));
		}
	}

	/// 桌面项目还用得着的图标，每项是边长和序号。桌面上已经没有的不再留。
	pub(super) fn desk_icons(&mut self, waiting: bool) -> Vec<(i32, usize)> {
		let Some(desk) = &mut self.desk else {
			return Vec::new();
		};
		if !waiting {
			// 没取到的下次变动时再试。
			desk.asked.clear();
		}
		if let Some(snapshot) = desk.snapshot.as_ref().filter(|_| !waiting) {
			let shown: HashSet<String> = snapshot.items.iter().map(|e| fold(&e.key)).collect();
			// 换过缩放比例或者图标大小以后，旧的大小也不再留。
			let sizes: HashSet<i32> = self.screens.iter().flat_map(|s| s.fences.iter().flat_map(|f| &f.tabs).filter(|t| t.group.desktop).map(|t| icon_size(s, t)).chain([s.loose.look().icon])).collect();
			desk.icons.retain(|(key, size), _| shown.contains(key) && sizes.contains(size));
		}
		desk.icons.iter().map(|((_, size), place)| (*size, *place)).collect()
	}

	/// 分区的位置、大小、卷起、标签的分组和次序有变化时写回配置，散放图标跟着避让。
	pub(super) fn keep_layout(&mut self) {
		let Some(desk) = &mut self.desk else {
			return;
		};
		let (fences, groups) = (desk.settings.fences.clone(), desk.settings.groups.clone());
		desk.settings.groups.clear();
		for screen in &self.screens {
			for f in &screen.fences {
				for tab in &f.tabs {
					if let Some(settings) = desk.settings.fences.iter_mut().find(|s| s.id == tab.group.id) {
						let bounds = f.resting();
						(settings.x, settings.y, settings.width, settings.height) = (bounds.left, bounds.top, bounds.width(), bounds.height());
						(settings.rolled_up, settings.locked, settings.layout_dpi) = (f.rolled_up, f.locked, (screen.metrics.scale * 96.0).round() as i32);
					}
				}
				if f.tabs.len() > 1 {
					let members: Vec<String> = f.tabs.iter().map(|t| t.group.id.clone()).collect();
					let extra = groups.iter().find(|g| g.members.iter().any(|m| members.contains(m))).map_or(Kept::NONE, |g| g.extra);
					desk.settings.groups.push(FenceGroup { members, active: f.tab().group.id.clone(), extra });
				}
			}
		}
		// 组的先后没有意义，不因为它重写一次。
		let same_groups = groups.len() == desk.settings.groups.len() && groups.iter().all(|g| desk.settings.groups.contains(g));
		if fences != desk.settings.fences || !same_groups {
			desk.save_soon();
			self.lay_out();
		}
	}

	/// 把桌面图标归入分区 `number` 的第 `index` 个前面，空的是放回桌面。
	pub(super) fn assign(&mut self, number: Option<usize>, keys: &[String], index: Option<usize>) {
		let shown = number.and_then(|n| self.find_tab(n)).map(|(s, f, t)| &self.screens[s].fences[f].tabs[t].group);
		let found = shown.map(|g| (g.id.clone(), g.items.iter().map(|i| sorting::order_key(i, true)).collect::<Vec<_>>()));
		let Some(desk) = &mut self.desk else {
			return;
		};
		let target = found.as_ref().and_then(|(id, _)| desk.settings.fences.iter().position(|f| f.id == *id));
		if number.is_some() && target.is_none() {
			return;
		}
		members::assign(&mut desk.settings.fences, target, keys);
		if let (Some(target), Some(index), Some((_, shown))) = (target, index, &found) {
			desk.settings.fences[target].custom_order = sorting::insert(shown, keys, index);
		}
		desk.save_soon();
		self.lay_out();
	}

	/// 把一直拖着的桌面图标放到桌面上松手的地方。
	pub(super) fn place_carried(&mut self, cursor: Point) {
		let monitors = self.monitors();
		let Some(desk) = &mut self.desk else {
			return;
		};
		let (Some(carried), Some(snapshot)) = (&desk.carried, &desk.snapshot) else {
			return;
		};
		let offset = Point { x: cursor.x - carried.from.x, y: cursor.y - carried.from.y };
		let loose = !carried.cells.is_empty();
		let still = unsafe { offset.x.abs() < GetSystemMetrics(SM_CXDRAG) && offset.y.abs() < GetSystemMetrics(SM_CYDRAG) };
		// 在原地松手不算移动。
		if loose && still {
			return;
		}
		let keys: Vec<String> = carried.keys.iter().filter(|k| snapshot.find(k).is_some()).cloned().collect();
		let dragged: Vec<(String, Option<Point>)> = keys.iter().map(|k| (k.clone(), carried.cells.get(&fold(k)).copied())).collect();
		if !loose {
			members::assign(&mut desk.settings.fences, None, &keys);
			desk.save_soon();
		}
		let snapshot = desk.snapshot.as_ref().expect("刚看过");
		let moves = snapshot.drop_at(&monitors, &dragged, offset, cursor, &members::fenced(&desk.settings.fences));
		desk.move_and_settle(&monitors, moves);
		self.lay_out();
	}

	/// 等这些文件出现在桌面上，再摆到松手的地方。
	pub(super) fn place_later(&mut self, paths: &[PathBuf], cursor: Point) {
		if let Some(desk) = &mut self.desk {
			desk.placing = Some((paths.iter().map(|p| p.to_string_lossy().into_owned()).collect(), cursor, now() + PLACE_WAIT));
			desk.send(&Command::Refresh);
		}
	}

	/// 按系统的「显示桌面图标」藏起或者露出散放图标。
	pub(super) fn show_loose(&mut self) {
		let hidden = self.veil.icons || self.desk.as_ref().is_some_and(|d| d.icons_off || d.relaying);
		for screen in &mut self.screens {
			match screen.loose.fade(&self.gpu, hidden) {
				Ok(changed) => self.dirty |= changed,
				Err(error) => log(format_args!("图标层淡入淡出失败：{error}")),
			}
		}
		if !hidden {
			self.settle_loose = Some(now() + crate::loose::FADE + 0.05);
		}
	}

	/// 启动和重启助手、接管、到点保存。返回下次要看的时刻。
	pub(super) fn tend_desk(&mut self) -> Result<Option<f64>> {
		let at = now();
		if self.settle_loose.take_if(|t| at >= *t).is_some() {
			self.screens.iter().try_for_each(Screen::settle)?;
			self.dirty = true;
		}
		let monitors = self.monitors();
		let loading = self.loading();
		let (Some(desk), Some(watcher)) = (&mut self.desk, &self.watcher) else {
			return Ok(self.settle_loose);
		};
		if desk.restart.take_if(|t| at >= *t).is_some() {
			desk.start_link(&watcher.reporter);
		}
		desk.tell_portals(self.screens.iter().flat_map(|s| &s.fences).flat_map(|f| &f.tabs).filter_map(|t| t.group.folder.as_ref()));
		let mut show = false;
		let mut next = vec![desk.restart, desk.save_at, self.settle_loose];
		match desk.phase {
			Phase::Loading(since) if !loading || at - since >= ICONS_WAIT => show = true,
			Phase::Loading(since) => next.push(Some(since + ICONS_WAIT)),
			Phase::Waiting if !desk.shown => {
				if at - desk.started >= SNAPSHOT_WAIT {
					log("一直读不到桌面图标，先显示分区");
					show = true;
				} else {
					next.push(Some(desk.started + SNAPSHOT_WAIT));
				}
			}
			Phase::Waiting | Phase::Taken => {}
		}
		if desk.save_at.is_some_and(|t| at >= t) {
			desk.save();
		}
		// 等着移出的成员和写回到点时再看一遍，那时可能没有新的快照。
		let due = desk.missing.due();
		if due.is_some_and(|t| at >= t)
			&& let Some(snapshot) = &desk.snapshot
			&& desk.missing.tidy(&mut desk.settings.fences, snapshot, &desk.folders, at, files::exists)
		{
			desk.save_soon();
			self.lay_out();
			return Ok(Some(at));
		}
		next.push(due);
		let late = desk.moving.values().map(|m| m.2 + MOVE_WAIT).reduce(f64::min);
		if late.is_some_and(|t| at >= t) {
			desk.settle(&monitors);
			self.lay_out();
			return Ok(Some(at));
		}
		next.push(late);
		if show {
			self.take_over()?;
		}
		Ok(next.into_iter().flatten().filter(|&t| t > at).reduce(f64::min))
	}

	/// 先把自己的画面显示出来，再藏起系统的图标，中间不会空着。
	fn take_over(&mut self) -> Result<()> {
		let shown = self.desk.as_ref().is_some_and(|d| d.shown);
		if self.desk.as_ref().is_some_and(|d| matches!(d.phase, Phase::Loading(_))) {
			self.fly_in()?;
		}
		self.commit()?;
		if !shown {
			self.show_windows()?;
			// 等这一次画面真的上了屏幕。
			let _ = unsafe { DwmFlush() };
		}
		let Some(desk) = &mut self.desk else {
			return Ok(());
		};
		desk.shown = true;
		if let Phase::Loading(since) = desk.phase {
			desk.phase = Phase::Taken;
			desk.send(&Command::Hide);
			if let Some(watcher) = &self.watcher {
				match Hook::start(watcher.reporter.clone()) {
					Ok(hook) => self.hook = Some(hook),
					Err(error) => log(format_args!("装不上鼠标和键盘钩子，桌面空白处不能框选，按键也不起作用：{error}")),
				}
			}
			log(format_args!("已接管桌面，从启动起 {:.2} 秒，读到图标以后 {:.2} 秒", process_age(), now() - since));
		}
		Ok(())
	}

	/// 退出之前：保存没写的配置，断开助手，由它恢复系统图标。
	pub(super) fn leave_desk(&mut self) {
		self.close_opacity(None);
		self.end_peek(false);
		self.hook = None;
		if let Some(desk) = &mut self.desk {
			desk.finish_saving();
			desk.link = None;
			if self.engine_started.is_some() || desk.settings.file_search_enabled && !desk.settings.use_external_everything {
				crate::finder::stop(desk.store_folder(), self.fake_engine);
			}
		}
	}

	/// 映射分区的文件夹交给后台线程盯着。
	pub(super) fn watch_portals(&mut self) {
		let tabs = self.screens.iter().flat_map(|s| s.fences.iter().flat_map(|f| &f.tabs).map(move |t| (s, t)));
		let requests: Vec<Request> = tabs.filter_map(|(s, t)| self.watch_request(s, t)).collect();
		requests.into_iter().for_each(|r| self.watch(r));
	}

	/// 列出并盯着一个文件夹。第一次有映射分区时顺便取标题前面的文件夹图标。
	pub(super) fn watch(&mut self, request: Request) {
		let Some(watcher) = &mut self.watcher else {
			return;
		};
		if !self.titled {
			self.titled = true;
			watcher.ask(Request::Titles(self.painter.title_icon_sizes()));
		}
		watcher.ask(request);
	}

	/// 列出并盯着一个标签的文件夹，桌面分区没有。
	pub(super) fn watch_request(&self, screen: &Screen, tab: &Tab) -> Option<Request> {
		let folder = tab.group.folder.clone()?;
		let settings = self.desk.as_ref().map(|d| &d.settings);
		let listing = Listing { hidden: settings.is_some_and(|s| s.show_hidden_files), smart: settings.and_then(|s| s.fence(&tab.group.id)).and_then(|f| f.smart.clone()).filter(|_| tab.smart) };
		Some(Request::Watch { group: tab.number, folder, size: icon_size(screen, tab), listing, by_kind: self.order_of(tab).by == SortField::Type })
	}

	/// 重新列一个标签的文件夹。
	pub(super) fn watch_again(&mut self, screen: usize, fence: usize, tab: usize) {
		let s = &self.screens[screen];
		if let Some(request) = self.watch_request(s, &s.fences[fence].tabs[tab]) {
			self.watch(request);
		}
	}

	/// 重新读桌面，一个桌面分区里的图标也重新取。
	/// 在桌面上按了 F5：有已经不在的项目就让资源管理器重新列一遍，散放图标的图像也重新取。
	pub(super) fn refresh_loose(&mut self) {
		let icons = |s: &Screen| s.loose.icons().iter().map(|i| (key_of(&i.item), s.loose.look().icon)).collect::<Vec<_>>();
		let wanted = self.screens.iter().flat_map(icons).collect();
		if let Some(desk) = &mut self.desk {
			desk.send(&Command::Repair);
		}
		self.ask_icons(wanted);
	}

	pub(super) fn refresh_desktop(&mut self, screen: usize, fence: usize, tab: usize) {
		let s = &self.screens[screen];
		let tab = &s.fences[fence].tabs[tab];
		let size = icon_size(s, tab);
		let wanted = tab.group.items.iter().map(|i| (key_of(i), size)).collect();
		if let Some(desk) = &mut self.desk {
			desk.send(&Command::Refresh);
		}
		self.ask_icons(wanted);
	}
}

fn write(store: &Store, settings: &AppSettings) {
	if let Err(error) = store.save(settings) {
		log(format_args!("保存配置失败：{error}"));
	}
}

fn current_len(desk: &Desk) -> usize {
	desk.snapshot.as_ref().map_or(0, |s| s.items.len())
}

fn key_of(item: &Item) -> String {
	item.path.as_ref().map_or(String::new(), |p| fold(&p.to_string_lossy()))
}
