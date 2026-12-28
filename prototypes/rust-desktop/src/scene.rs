//! 分区里的内容，以及演示用的分区。演示的名称都是虚构的，不读取真实桌面。

use std::path::PathBuf;
use std::time::SystemTime;

use windows::Win32::Foundation::{FILETIME, SYSTEMTIME};
use windows::Win32::System::Time::{FileTimeToSystemTime, SystemTimeToTzSpecificLocalTime};

use crate::frame::Style;
use crate::privacy::Mask;
use crate::skin::Skin;
use crate::text::{self, file_size};

#[derive(Clone, Default)]
pub struct Item {
	pub name: String,
	/// 文件是完整路径，此电脑等系统图标是 `::{CLSID}`。演示内容没有。
	pub path: Option<PathBuf>,
	/// 在图标大图里的序号，还没取到时为空。
	pub icon: Option<usize>,
	pub selected: bool,
	/// 第几个选中的，大的在后。最后选中的展开完整名称。
	pub turn: u64,
	/// 高亮的颜色。
	pub mark: Option<[f32; 3]>,
	/// 高亮藏起了多少，1 是完全不显示。飞过的图标等全部落定才一起淡入。
	pub veil: f32,
	/// 名称在分区里排成几行，还没量过是 0。
	pub lines: u32,
	/// 正飞过来，落地之前先不画。
	pub away: bool,
	/// 正在改名，名称的位置上是输入框。
	pub editing: bool,
	/// 剪切了还没粘贴，图标半透明。
	pub dim: bool,
	/// 文件有隐藏属性，图标也是半透明的。
	pub faint: bool,
	/// 拖着东西停在它上面，松手会交给它处理。
	pub aimed: bool,
	/// 自由摆放时记下的列和行。
	pub place: Option<(i32, i32)>,
	pub folder: bool,
	/// 真正的文件或文件夹，可以移动和复制。系统图标不是。
	pub file: bool,
	pub size: u64,
	pub modified: Option<SystemTime>,
	/// 详细信息视图里的类型。
	pub kind: String,
}

impl Item {
	/// 详细信息视图里的修改日期、类型和大小。系统图标没有日期和大小，文件夹没有大小。
	pub fn details(&self) -> [String; 3] {
		let modified = self.modified.filter(|_| self.file).map_or_else(String::new, local_time);
		let size = if self.file && !self.folder { file_size(self.size) } else { String::new() };
		[modified, self.kind.clone(), size]
	}
}

/// 展开完整名称的是第几个：选中的里面最后一个。
pub fn last_chosen<'a>(items: impl Iterator<Item = &'a Item>) -> Option<usize> {
	items.enumerate().filter(|(_, i)| i.selected && !i.editing).max_by_key(|(_, i)| i.turn).map(|(index, _)| index)
}

/// 按本地时间写成「2026/1/2 03:04」。
pub fn local_time(time: SystemTime) -> String {
	// 1601 年起的 100 纳秒数，和文件系统的时间一样。
	const EPOCH: u64 = 116_444_736_000_000_000;
	let ticks = time.duration_since(SystemTime::UNIX_EPOCH).map_or(EPOCH, |d| EPOCH + (d.as_nanos() / 100) as u64);
	let file = FILETIME { dwLowDateTime: ticks as u32, dwHighDateTime: (ticks >> 32) as u32 };
	let (mut universal, mut local) = (SYSTEMTIME::default(), SYSTEMTIME::default());
	let read = unsafe { FileTimeToSystemTime(&file, &mut universal).and_then(|()| SystemTimeToTzSpecificLocalTime(None, &universal, &mut local)) };
	read.map_or_else(|_| String::new(), |()| format!("{}/{}/{} {:02}:{:02}", local.wYear, local.wMonth, local.wDay, local.wHour, local.wMinute))
}

/// 一个分区的内容。
#[derive(Default)]
pub struct Group {
	/// 在配置里的编号，演示和测试文件夹没有。
	pub id: String,
	pub title: String,
	/// 映射分区的文件夹。
	pub folder: Option<PathBuf>,
	/// 桌面分区，内容是桌面上的图标。
	pub desktop: bool,
	pub items: Vec<Item>,
}

/// 一个标签。不显示的标签只有这些，没有画面。
pub struct Tab {
	/// 是全部分区里的第几个，后台线程用这个编号。
	pub number: usize,
	/// 正显示的内容，进了子文件夹时 `folder` 是那个子文件夹。
	pub group: Group,
	/// 进了子文件夹时，分区映射的是哪个文件夹。
	pub root: Option<PathBuf>,
	/// 筛选框里写着什么，没有打开时为空。
	pub typed: Option<String>,
	/// 整理过的筛选文字，空的是全部显示。
	filter: String,
	/// 被筛掉的项目，和它们原来排在第几个。
	rest: Vec<(usize, Item)>,
	/// 只显示符合条件的文件。
	pub smart: bool,
	/// 内容读到过了。没读到之前不能说它是空的。
	pub listed: bool,
	/// 内容向下滚了多少。
	pub scroll: i32,
	pub style: Style,
	pub skin: Skin,
	/// 名称的行数是按多宽量的。
	pub measured: i32,
	/// 映射的文件夹不在了。
	pub missing: bool,
	/// 隐私模式要给它打什么码。
	pub mask: Mask,
	/// 设了密码锁。
	pub guarded: bool,
	/// 设了密码锁，还没有验证：全部项目都收起来，什么也不显示。
	pub sealed: bool,
	/// 验证通过了，什么时候重新锁上。
	pub pass: Option<Pass>,
}

/// 验证通过以后什么时候重新锁上，时刻都是秒。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pass {
	/// 刚验证完鼠标还没有回到分区里，先等到这个时刻。
	pub grace: f64,
	/// 下次什么时候看鼠标还在不在里面。
	pub due: f64,
}

/// 刚解开时鼠标多半还在对话框上，最多等这么久让它回来，秒。
const GRACE: f64 = 5.0;

impl Pass {
	/// 刚通过验证，每隔 `after` 秒看一次。
	pub const fn new(at: f64, after: f64) -> Self {
		Self { grace: at + GRACE, due: at + after }
	}

	/// 鼠标离开了，重新算时间。
	pub const fn leave(&mut self, at: f64, after: f64) {
		self.due = at + after;
	}

	/// 到点了就看一次，返回要不要锁上。鼠标回来过一次以后，再离开就按 `after` 算，不再等满宽限。
	pub fn over(&mut self, at: f64, inside: bool, busy: bool, after: f64) -> bool {
		if at < self.due {
			return false;
		}
		if inside {
			self.grace = 0.0;
		}
		let stay = inside || busy || at < self.grace;
		if stay {
			self.due = at + after;
		}
		!stay
	}
}

impl Tab {
	pub fn new(number: usize, group: Group, style: Style) -> Self {
		let (root, typed, filter, rest) = (None, None, String::new(), Vec::new());
		Self { number, group, root, typed, filter, rest, smart: false, listed: false, scroll: 0, style, skin: Skin::DEMO, measured: 0, missing: false, mask: Mask::default(), guarded: false, sealed: false, pass: None }
	}

	/// 这些项目先不画，或者重新画出来。返回正显示着的里面变了的是第几个。
	pub fn set_away(&mut self, keys: &[String], away: bool) -> Vec<usize> {
		let change = |item: &mut Item| item.away != away && item.path.as_ref().is_some_and(|p| keys.contains(&crate::text::fold(&p.to_string_lossy()))) && {
			(item.away, item.veil) = (away, if away { 1.0 } else { item.veil });
			true
		};
		self.rest.iter_mut().for_each(|(_, item)| {
			change(item);
		});
		self.group.items.iter_mut().enumerate().filter_map(|(i, item)| change(item).then_some(i)).collect()
	}

	/// 换了显示器的缩放比例，图标要按新的大小重取，名称的行数重新量。
	pub fn forget_icons(&mut self) {
		self.all_mut().for_each(|item| (item.icon, item.lines) = (None, 0));
		self.measured = 0;
	}

	/// 分区映射的文件夹，不管有没有进子文件夹。
	pub const fn mapped(&self) -> Option<&PathBuf> {
		if self.root.is_some() { self.root.as_ref() } else { self.group.folder.as_ref() }
	}

	/// 正按文字筛选。
	pub const fn filtered(&self) -> bool {
		!self.filter.is_empty()
	}

	/// 全部项目，包括被筛掉的，不管次序。
	pub fn all(&self) -> impl Iterator<Item = &Item> {
		self.group.items.iter().chain(self.rest.iter().map(|r| &r.1))
	}

	pub fn all_mut(&mut self) -> impl Iterator<Item = &mut Item> {
		self.group.items.iter_mut().chain(self.rest.iter_mut().map(|r| &mut r.1))
	}

	/// 没有画面的项目：被筛掉的，标签没有显示时还有其余的。
	pub fn unseen_mut(&mut self, active: bool) -> impl Iterator<Item = &mut Item> {
		let shown = if active { &mut [][..] } else { &mut self.group.items[..] };
		shown.iter_mut().chain(self.rest.iter_mut().map(|r| &mut r.1))
	}

	/// 全部项目按排好的次序，被筛掉的也在原来的位置。
	pub fn ordered(&self) -> Vec<&Item> {
		let mut all: Vec<&Item> = self.group.items.iter().collect();
		self.rest.iter().for_each(|(index, item)| all.insert(*index, item));
		all
	}

	/// 取走全部项目，被筛掉的回到原来的位置。
	pub fn take(&mut self) -> Vec<Item> {
		let mut shown = std::mem::take(&mut self.group.items);
		if self.rest.is_empty() {
			return shown;
		}
		let mut shown = shown.drain(..);
		let mut all = Vec::with_capacity(shown.len() + self.rest.len());
		for (index, item) in self.rest.drain(..) {
			all.extend(shown.by_ref().take(index - all.len()));
			all.push(item);
		}
		all.extend(shown);
		all
	}

	/// 按设置和有没有验证过，把内容锁起来或者露出来，返回有没有变。
	pub fn guard(&mut self, guarded: bool) -> bool {
		self.guarded = guarded;
		self.pass = self.pass.filter(|_| guarded);
		let sealed = guarded && self.pass.is_none();
		if sealed == self.sealed {
			return false;
		}
		let all = self.take();
		self.sealed = sealed;
		self.put(all);
		true
	}

	/// 换上全部项目，按筛选藏起一些，锁着时全部藏起来。藏起来的不留选中。
	pub fn put(&mut self, all: Vec<Item>) {
		if self.sealed {
			self.rest = all.into_iter().map(|item| Item { selected: false, editing: false, aimed: false, ..item }).enumerate().collect();
			return;
		}
		if self.filter.is_empty() {
			self.group.items = all;
			return;
		}
		for (index, mut item) in all.into_iter().enumerate() {
			if crate::pinyin::rank(&item.name, &self.filter).is_some() {
				self.group.items.push(item);
			} else {
				item.selected = false;
				self.rest.push((index, item));
			}
		}
	}

	/// 换一段筛选文字，返回显示的内容有没有变。
	pub fn sift(&mut self, typed: Option<String>) -> bool {
		let filter = crate::pinyin::query(typed.as_deref().unwrap_or(""));
		self.typed = typed;
		if filter == self.filter {
			return false;
		}
		let all = self.take();
		self.filter = filter;
		self.put(all);
		true
	}

	/// 空着的时候写什么。还没读到内容，或者有内容时没有。
	pub fn empty_text(&self) -> Option<String> {
		if !self.listed || self.sealed || !self.group.items.is_empty() {
			return None;
		}
		Some(match &self.group.folder {
			_ if !self.rest.is_empty() => text::empty_no_match(self.typed.as_deref().unwrap_or("").trim()),
			None if self.group.desktop => text::empty_desktop_fence().to_owned(),
			None => return None,
			Some(folder) if self.missing => text::empty_folder_missing(&folder.to_string_lossy()),
			Some(_) if self.smart => text::empty_smart_fence().to_owned(),
			Some(_) => text::empty_folder_fence().to_owned(),
		})
	}

	/// 进了子文件夹时，从映射的文件夹到现在这个，每一级的名称和路径。
	pub fn levels(&self) -> Vec<(String, PathBuf)> {
		let (Some(root), Some(folder)) = (&self.root, &self.group.folder) else {
			return Vec::new();
		};
		let mut path = root.clone();
		let mut levels = vec![(self.group.title.clone(), path.clone())];
		for part in folder.strip_prefix(root).into_iter().flat_map(|p| p.components()) {
			path.push(part);
			levels.push((part.as_os_str().to_string_lossy().into_owned(), path.clone()));
		}
		levels
	}
}

/// 前几个演示分区。图标由调用方按顺序填。
pub fn demo(count: usize) -> Vec<Group> {
	let item = |name: &&str| Item { name: (*name).to_owned(), ..Default::default() };
	FENCES[..count].iter().map(|f| Group { title: f.title.to_owned(), items: f.items.iter().map(item).collect(), ..Default::default() }).collect()
}

/// 一个分区的标题和图标名称。
pub struct Sample {
	pub title: &'static str,
	pub items: &'static [&'static str],
}

/// 六个分区、共 60 个图标。
pub const FENCES: [Sample; 6] = [
	Sample {
		title: "工作文档",
		items: &["季度总结", "会议纪要", "预算表", "排期", "合同范本", "发布计划", "访谈记录", "流程图", "报价单", "周报", "培训材料", "归档说明"],
	},
	Sample { title: "图片素材", items: &["海岸", "城市夜景", "图标草稿", "封面备选", "纹理", "截图合集", "山谷", "配色参考", "插画线稿", "样张"] },
	Sample {
		title: "常用程序",
		items: &["记事本", "计算器", "浏览器", "音乐播放器", "压缩工具", "终端", "画图", "录屏", "词典", "日历", "邮件客户端", "图片查看器"],
	},
	Sample { title: "项目资料", items: &["需求说明", "接口文档", "原型图", "测试用例", "数据字典", "部署手册", "代码片段", "评审意见", "变更记录"] },
	Sample { title: "下载", items: &["安装包", "字体", "示例工程", "论文", "电子书", "地图", "驱动程序", "备份", "一个名字特别长的压缩文件"] },
	Sample { title: "临时", items: &["新建文本", "草稿一", "草稿二", "待整理", "对比图", "便签", "草稿三", "旧版本"] },
];

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn filtered_items_come_back_where_they_were() {
		let mut tab = Tab::new(0, Group::default(), Style::default());
		let named = |name: &str| Item { name: name.to_owned(), selected: true, ..Default::default() };
		let names = |items: &[Item]| items.iter().map(|i| i.name.clone()).collect::<Vec<_>>();
		tab.put(["报价", "合同", "报告", "清单", "报表"].map(named).to_vec());
		assert!(tab.sift(Some("bao".to_owned())) && !tab.sift(Some(" BAO ".to_owned())));
		assert_eq!(names(&tab.group.items), ["报价", "报告", "报表"]);
		assert!(tab.sift(Some("报告".to_owned())));
		assert_eq!((names(&tab.group.items), tab.all().count()), (vec!["报告".to_owned()], 5));
		assert!(tab.sift(None));
		assert_eq!(names(&tab.group.items), ["报价", "合同", "报告", "清单", "报表"]);
		assert_eq!(tab.group.items.iter().map(|i| i.selected).collect::<Vec<_>>(), [false, false, true, false, false]);
	}

	#[test]
	fn an_unlocked_zone_locks_itself_again() {
		// 解开以后鼠标一直没有回来：等满宽限。
		let mut pass = Pass::new(10.0, 3.0);
		assert!(!pass.over(12.9, false, false, 3.0) && !pass.over(13.0, false, false, 3.0));
		assert!(pass.due == 16.0 && pass.over(16.0, false, false, 3.0));
		// 回来过，再离开就按设置的时间。
		let mut pass = Pass::new(10.0, 1.0);
		assert!(!pass.over(11.0, true, false, 1.0));
		pass.leave(11.5, 1.0);
		assert!(!pass.over(12.0, false, false, 1.0) && pass.over(12.5, false, false, 1.0));
		// 正忙着的时候不锁。
		let mut pass = Pass { grace: 0.0, due: 1.0 };
		assert!(!pass.over(1.0, false, true, 1.0) && pass.over(2.0, false, false, 1.0));
	}

	#[test]
	fn a_password_puts_everything_away() {
		let mut tab = Tab::new(0, Group { desktop: true, ..Group::default() }, Style::default());
		let named = |name: &str| Item { name: name.to_owned(), selected: true, ..Default::default() };
		let names = |tab: &Tab| tab.group.items.iter().map(|i| (i.name.clone(), i.selected)).collect::<Vec<_>>();
		(tab.listed, tab.filter) = (true, crate::pinyin::query("bao"));
		tab.put(["报价", "合同", "报告"].map(named).to_vec());
		assert!(tab.guard(true) && !tab.guard(true));
		assert!(tab.sealed && tab.group.items.is_empty() && tab.all().count() == 3 && tab.empty_text().is_none());
		// 锁着的时候内容变了也不露出来。
		let mut all = tab.take();
		all.push(named("报表"));
		tab.put(all);
		assert!(tab.group.items.is_empty() && tab.all().all(|i| !i.selected));
		tab.pass = Some(Pass { grace: 0.0, due: 0.0 });
		assert!(tab.guard(true) && !tab.sealed);
		assert_eq!(names(&tab), ["报价", "报告", "报表"].map(|n| (n.to_owned(), false)));
		// 取消了密码锁，下次再锁要重新验证。
		assert!(!tab.guard(false) && tab.pass.is_none() && tab.guard(true));
	}

	#[test]
	fn a_subfolder_is_split_into_levels() {
		let group = Group { title: "下载".to_owned(), folder: Some("D:\\甲\\乙\\丙".into()), ..Default::default() };
		let mut tab = Tab::new(0, group, Style::default());
		assert!(tab.levels().is_empty());
		tab.root = Some("D:\\甲".into());
		let levels = tab.levels();
		assert_eq!(levels.iter().map(|l| l.0.as_str()).collect::<Vec<_>>(), ["下载", "乙", "丙"]);
		assert_eq!(levels[1].1, PathBuf::from("D:\\甲\\乙"));
	}

	#[test]
	fn sixty_icons_fit_twelve_per_fence() {
		assert_eq!(FENCES.iter().map(|f| f.items.len()).sum::<usize>(), 60);
		assert!(FENCES.iter().all(|f| f.items.len() <= 12));
	}
}
