//! 改名、删除、剪贴板和新建文件夹。规则与 WPF 版 `Views/ItemOps.cs`、`Views/ClickToRename.cs` 一致。
//!
//! 真正动文件的都在子进程里做，见 [`crate::operate`]。

use windows::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, GetDoubleClickTime, KEYEVENTF_KEYUP, VK_LBUTTON, VK_NONAME, keybd_event};

use windows::Win32::System::DataExchange::AddClipboardFormatListener;

use super::edit::{Look, Purpose};
use super::*;
use crate::desktop::agent;
use crate::desktop::host::PASTE;
use crate::desktop::layout::Renamed;
use crate::disk::{self, Disk};
use crate::desktop::host::is_desktop;
use crate::menu::{Request, Subject};
use crate::operate::{self, Outcome, Task};
use crate::text::fold;

/// 新建的项目要等资源管理器或者文件夹的列表更新才出现，最多等这么久。
const RENAME_WAIT: f64 = 5.0;

/// 改名以后，资源管理器的列表最多落后这么久。
const CATCH_UP: f64 = 3.0;

/// 做完以后接着做的事。
pub(super) type After = Box<dyn FnOnce(&mut App, Outcome) -> Result<()>>;

/// 单击了唯一选中的图标的名称，过了双击的时间还没有第二下就开始改名。
pub(super) struct NameClick {
	window: HWND,
	path: PathBuf,
	/// 松开以后才开始算时间。
	due: Option<f64>,
}

impl NameClick {
	pub(super) const fn released(&self) -> bool {
		self.due.is_some()
	}
}

/// 等着出现以后开始改名的项目。
pub(super) struct RenameSoon {
	path: PathBuf,
	until: f64,
}

/// 用户写的新名称换成文件名。显示的名称省略了扩展名时，原来的扩展名留着。
fn file_name(typed: &str, shown: &str, path: &Path, folder: bool) -> String {
	let extension = path.extension().filter(|_| !folder).map(|e| format!(".{}", e.to_string_lossy()));
	match extension.filter(|e| !fold(shown).ends_with(&fold(e))) {
		Some(extension) => format!("{typed}{extension}"),
		None => typed.to_owned(),
	}
}

/// Windows 的文件名里不能有这些字符。
fn allowed(name: &str) -> bool {
	!name.chars().any(|c| c < ' ' || r#"\/:*?"<>|"#.contains(c))
}

/// 一开始选中几个 UTF-16 单元：扩展名之前的部分，文件夹是全部。
pub(super) fn stem(name: &str, folder: bool) -> Option<usize> {
	name.rfind('.').filter(|&dot| dot > 0 && !folder).map(|dot| name[..dot].encode_utf16().count())
}

/// 系统没有报告过的错误，用什么标题告诉用户。
fn title(task: &Task) -> &'static str {
	match task {
		Task::Move { .. } | Task::Copy { .. } | Task::Link { .. } => text::drop_failed_title(),
		Task::Delete { .. } => text::delete(),
		Task::Rename { .. } | Task::Retitle { .. } => text::rename_title(),
		Task::Clip { .. } => text::menu_copy(),
		// 菜单里的快捷键不要。
		Task::Paste { .. } => text::menu_paste().split('\t').next().unwrap_or_default(),
	}
}

/// 里面有没有桌面上的磁盘图标。
pub(super) fn holds_disk(paths: &[PathBuf]) -> bool {
	paths.iter().any(|p| disk::letter(&p.to_string_lossy()).is_some())
}

impl App {
	/// 交给子进程去做，做完以后接着做 `then`。
	///
	/// 自动测试不删除，也不碰和真实桌面共用的剪贴板和系统图标的名称，只记下来，结果由测试给。
	pub(super) fn operate(&mut self, task: Task, then: impl FnOnce(&mut Self, Outcome) -> Result<()> + 'static) -> Result<()> {
		self.start_task(task, then).map(|_| ())
	}

	/// 同 `operate`，返回这是第几件，没有真的开始做就没有。
	pub(super) fn start_task(&mut self, task: Task, then: impl FnOnce(&mut Self, Outcome) -> Result<()> + 'static) -> Result<Option<u64>> {
		if self.isolated && matches!(task, Task::Delete { .. } | Task::Retitle { .. } | Task::Clip { .. } | Task::Paste { .. }) {
			self.performed.push(task);
			return self.outcomes.pop_front().map_or(Ok(()), |outcome| then(self, outcome)).map(|()| None);
		}
		let Some(watcher) = &self.watcher else {
			return Ok(None);
		};
		self.operations += 1;
		self.operating.insert(self.operations, (title(&task), Box::new(then)));
		if !self.isolated {
			// 系统只让最近有输入的程序换前台，桌面在前台时按的键不算本程序的。发一个没人用的键，确认框才能弹在最前面。
			unsafe { keybd_event(VK_NONAME.0 as u8, 0, KEYEVENTF_KEYUP, 0) };
		}
		jobs::operate(self.operations, task, watcher.reporter.clone());
		Ok(Some(self.operations))
	}

	/// 这一件还在做。
	pub fn busy_with(&self, number: u64) -> bool {
		self.operating.contains_key(&number)
	}

	/// 子进程做完了。
	pub(super) fn operated(&mut self, number: u64, outcome: Outcome) -> Result<()> {
		let Some((title, then)) = self.operating.remove(&number) else {
			return Ok(());
		};
		if let Some(error) = &outcome.error {
			self.tell(title, error.trim().to_owned())?;
		}
		then(self, outcome)
	}

	/// 不弹菜单，直接执行系统菜单里的一条命令。
	fn invoke(&mut self, verb: &str, paths: Vec<PathBuf>) {
		if paths.is_empty() {
			return;
		}
		// 自动测试不真的执行：「删除」会改掉用户真实桌面上的系统图标。
		if self.isolated {
			return self.invoked.push((verb.to_owned(), paths));
		}
		if let Some(watcher) = &self.watcher {
			unsafe { keybd_event(VK_NONAME.0 as u8, 0, KEYEVENTF_KEYUP, 0) };
			let menu = Menu::start(watcher.reporter.clone());
			let subject = Subject::Items(paths);
			menu.show(Request { verb: verb.to_owned(), system: self.has_system(&subject), subject, started: now(), ..Default::default() });
			self.menus += 1;
		}
	}

	/// 里面有没有此电脑这样的系统图标。它们也可能有真实的路径，要看它自己是什么。
	pub(super) fn has_system(&self, subject: &Subject) -> bool {
		let Subject::Items(paths) = subject else {
			return false;
		};
		paths.iter().any(|p| self.find_item(p).is_some_and(|at| !self.item(at).file))
	}

	/// 属性窗口，作用于从当前图标发起时合得到一起的那些。
	pub(super) fn properties(&mut self) -> Result<()> {
		let all = self.ordered();
		if let Some(at) = self.current(&all).map(|i| all[i]) {
			let paths = self.gather(at);
			if !self.refuse_disks(&paths)? {
				self.invoke("properties", paths);
			}
		}
		Ok(())
	}

	/// 选中的全部项目的路径。
	fn chosen_paths(&self) -> Vec<PathBuf> {
		self.chosen_items().into_iter().filter_map(|at| self.item(at).path.clone()).collect()
	}

	/// 一个标签正显示的文件夹，桌面分区是用户的桌面。文件夹不在了就没有。
	pub(super) fn target_folder(&self, number: usize) -> Option<PathBuf> {
		let (screen, fence, tab) = self.find_tab(number)?;
		let t = &self.screens[screen].fences[fence].tabs[tab];
		if t.sealed {
			return None;
		}
		if t.group.desktop { self.desk.as_ref()?.folders.first().cloned() } else { t.group.folder.clone().filter(|_| !t.missing) }
	}

	pub(super) fn on_desktop(&self, number: Option<usize>) -> bool {
		number.is_none_or(|n| self.find_tab(n).is_some_and(|(s, f, t)| self.screens[s].fences[f].tabs[t].group.desktop))
	}

	/// 桌面上的磁盘图标，没有就不是。刚换了资源管理器、还没重新认出来的也没有。
	pub(super) fn disk(&self, path: &Path) -> Option<&Disk> {
		self.entry(path)?.disk.as_ref()
	}

	/// 这些磁盘图标都还在，也都没有换过。
	pub(super) fn still_there(&self, disks: &[Disk]) -> bool {
		disks.iter().all(|disk| self.disk(Path::new(&disk::key_of(disk.letter))) == Some(disk))
	}

	/// 里面有磁盘图标时说一声做不了，一起选中的别的也都不动。返回有没有。
	fn refuse_disks(&mut self, paths: &[PathBuf]) -> Result<bool> {
		let any = holds_disk(paths);
		if any {
			self.tell(text::settings::disk_icon(), text::settings::disk_action_unavailable().to_owned())?;
		}
		Ok(any)
	}

	/// 桌面上的项目在快照里的样子。
	pub(super) fn entry(&self, path: &Path) -> Option<&crate::desktop::layout::Entry> {
		self.desk.as_ref()?.snapshot.as_ref()?.find(&path.to_string_lossy())
	}

	/// 删除整个桌面上选中的全部图标。`erase` 是不经过回收站。
	///
	/// 此电脑这类系统图标用它们自己的「删除」命令，只是从桌面上移除。用户文件夹这类有真实路径的不处理，免得误删整个文件夹。
	pub(super) fn delete(&mut self, erase: bool) -> Result<()> {
		if self.refuse_disks(&self.chosen_paths())? {
			return Ok(());
		}
		let paths: Vec<(PathBuf, bool)> = self.chosen_items().into_iter().map(|at| self.item(at)).filter_map(|i| Some((i.path.clone()?, i.file))).collect();
		let files: Vec<PathBuf> = paths.iter().filter(|p| p.1).map(|p| p.0.clone()).collect();
		let system = paths.iter().filter(|(p, file)| !file && p.to_string_lossy().starts_with("::") && self.entry(p).is_some_and(|e| e.can_delete));
		let system: Vec<PathBuf> = system.map(|p| p.0.clone()).collect();
		if files.is_empty() || system.is_empty() {
			return self.delete_these(files, system, erase, false);
		}
		// 系统的确认框只数得到真实文件，混在一起时先说清楚全部有哪些。
		let question = Question::Message {
			title: text::delete_mixed_title().to_owned(),
			text: text::delete_mixed_confirm(files.len(), system.len(), erase),
			buttons: vec![text::delete().to_owned(), text::cancel().to_owned()],
			probe: false,
		};
		self.ask(question, move |app, answer| if answer == Answer::Button(0) { app.delete_these(files, system, erase, true) } else { Ok(()) })
	}

	fn delete_these(&mut self, files: Vec<PathBuf>, system: Vec<PathBuf>, erase: bool, confirmed: bool) -> Result<()> {
		if files.is_empty() {
			self.invoke("delete", system);
			return Ok(());
		}
		self.operate(Task::Delete { paths: files, erase, confirmed }, move |app, outcome| {
			// 取消了或者没删成，就不再动一起选中的系统图标。
			if !outcome.aborted {
				app.invoke("delete", system);
			}
			Ok(())
		})
	}

	/// 选中的文件放进剪贴板，系统图标不算。
	pub(super) fn clip(&mut self, cut: bool) -> Result<()> {
		if self.refuse_disks(&self.chosen_paths())? {
			return Ok(());
		}
		let paths: Vec<PathBuf> = self.chosen_items().into_iter().map(|at| self.item(at)).filter(|i| i.file).filter_map(|i| i.path.clone()).collect();
		if paths.is_empty() { Ok(()) } else { self.operate(Task::Clip { paths, cut }, |_, _| Ok(())) }
	}

	/// 粘贴到一个标签里，空的是桌面，由资源管理器去做。
	pub(super) fn paste(&mut self, number: Option<usize>) -> Result<()> {
		let Some(number) = number else {
			self.tell_desktop(PASTE);
			return Ok(());
		};
		let Some(folder) = self.target_folder(number) else {
			return Ok(());
		};
		self.operate(Task::Paste { folder }, move |app, outcome| {
			if app.on_desktop(Some(number)) && !outcome.made.is_empty() {
				let keys: Vec<String> = outcome.made.iter().map(|m| m.1.to_string_lossy().into_owned()).collect();
				app.assign(Some(number), &keys, None);
			}
			Ok(())
		})
	}

	/// 让资源管理器的桌面执行它自己的命令。
	pub(super) fn tell_desktop(&mut self, command: u32) {
		// 替身桌面里也是系统自己的列表，会真的去读剪贴板、撤销用户刚做的事。
		if self.isolated {
			return self.invoked.push((format!("desktop {command:X}"), Vec::new()));
		}
		if let Some(desk) = &mut self.desk {
			desk.send(&agent::Command::Run(command));
		}
	}

	/// 新建一个文件夹，出现以后开始改名。桌面分区的建在桌面上，再归入这个分区。
	pub(super) fn new_folder(&mut self, number: usize) -> Result<()> {
		let Some(folder) = self.target_folder(number) else {
			return Ok(());
		};
		let path = operate::unused(&folder, text::new_folder_name(), "");
		if let Err(error) = std::fs::create_dir(&path) {
			return self.tell(text::menu_new_folder(), text::new_folder_failed(&text::reason(&error)));
		}
		if self.on_desktop(Some(number)) {
			self.assign(Some(number), &[path.to_string_lossy().into_owned()], None);
			if let Some(desk) = &mut self.desk {
				desk.send(&agent::Command::Refresh);
			}
		}
		self.rename_soon(path);
		Ok(())
	}

	/// 等这个项目出现以后开始改名。
	pub(super) fn rename_soon(&mut self, path: PathBuf) {
		self.rename_soon = Some(RenameSoon { path, until: now() + RENAME_WAIT });
	}

	/// 看等着的项目有没有出现，单击名称以后是不是该开始改名了。返回下次要看的时刻。
	pub(super) fn tend_rename(&mut self) -> Result<Option<f64>> {
		self.follow_field()?;
		if let Some(soon) = &self.rename_soon {
			if let Some(at) = self.find_item(&soon.path) {
				self.rename_soon = None;
				self.begin_rename(at)?;
			} else if now() > soon.until {
				log("等了一阵子也没有等到新建的项目，没能开始改名");
				self.rename_soon = None;
			}
		}
		if let Some(click) = self.name_click.take_if(|c| c.due.is_some_and(|due| now() >= due)) {
			self.name_clicked(&click)?;
		}
		let click = self.name_click.as_ref().and_then(|c| c.due);
		Ok(click.into_iter().chain(self.rename_soon.as_ref().map(|s| s.until)).reduce(f64::min))
	}

	/// 隐私模式里这个名称打着码，点它不改名。
	fn hides_name(&self, at: At) -> bool {
		self.mask_at(at).item(self.hovered_item() == Some(at), false).names
	}

	/// 过了双击的时间，还是只选中它，按键也松开了，就开始改名。
	fn name_clicked(&mut self, click: &NameClick) -> Result<()> {
		let front = unsafe { GetForegroundWindow() };
		let ready = self.isolated || (unsafe { GetAsyncKeyState(i32::from(VK_LBUTTON.0)) } >= 0 && (front == click.window || is_desktop(front)));
		match self.chosen_items()[..] {
			[at] if ready && self.item(at).path.as_ref() == Some(&click.path) && !self.hides_name(at) => self.begin_rename(at),
			_ => Ok(()),
		}
	}

	/// 按下了一个图标。它原来就是唯一选中的，又正好按在名称上，就可能是要改名。
	pub(super) fn press_name(&mut self, window: HWND, at: At, point: Point) {
		let sole = self.item(at).selected && self.chosen_items().len() == 1;
		if let Some(path) = self.item(at).path.clone().filter(|_| sole && !self.hides_name(at) && self.name_text(at).contains(point)) {
			self.name_click = Some(NameClick { window, path, due: None });
		}
	}

	/// 松开时还在同一个图标上，开始算时间。
	pub(super) fn release_name(&mut self, at: Option<At>) {
		let path = at.and_then(|at| self.item(at).path.clone());
		self.name_click.take_if(|c| path.as_ref() != Some(&c.path));
		if let Some(click) = &mut self.name_click {
			click.due = Some(now() + f64::from(unsafe { GetDoubleClickTime() }) / 1000.0);
		}
	}

	/// 一个项目现在在哪里，散放着或者在正显示的标签里。
	pub(super) fn find_item(&self, path: &Path) -> Option<At> {
		let key = fold(&path.to_string_lossy());
		self.places().into_iter().find(|&at| self.item(at).path.as_ref().is_some_and(|p| fold(&p.to_string_lossy()) == key))
	}

	/// 完整名称展开着时一共几行。
	fn opened(&self, at: At) -> Option<u32> {
		let s = &self.screens[at.screen];
		let open = if let Home::Fence(fence) = at.home { s.fences[fence].open } else { s.loose.open() };
		open.filter(|o| o.0 == at.index).map(|o| o.1)
	}

	/// 名称的位置，屏幕坐标。图标视图里是放得下两行的范围，`open` 有值时放得下这么多行。
	fn name_room(&self, at: At, open: Option<u32>) -> Rect {
		let s = &self.screens[at.screen];
		match at.home {
			Home::Desktop => {
				let cell = s.loose.icons()[at.index].cell;
				let look = s.loose.look();
				open.map_or_else(|| look.label(), |lines| look.open_label(lines)).offset(cell.x, cell.y)
			}
			Home::Fence(fence) => {
				let (f, whole, frame) = (&s.fences[fence], s.fences[fence].whole(), s.frame(fence));
				let cell = frame.cell(&f.flow, f.tab().scroll, at.index);
				open.map_or_else(|| frame.name(cell), |lines| frame.open_name(cell, lines)).offset(whole.left, whole.top)
			}
		}
	}

	/// 名称居中排成几行，而不是在图标右边排成一行。
	fn stacked(&self, at: At) -> bool {
		match at.home {
			Home::Desktop => true,
			Home::Fence(fence) => self.screens[at.screen].fences[fence].style().view == crate::settings::FenceView::Icons,
		}
	}

	/// 名称的文字实际占的屏幕范围。
	pub(super) fn name_text(&self, at: At) -> Rect {
		let open = self.opened(at);
		let (room, stacked, scale) = (self.name_room(at, open), self.stacked(at), self.screens[at.screen].metrics.scale);
		if let Home::Fence(fence) = at.home
			&& stacked
			&& !self.screens[at.screen].fences[fence].style().names
		{
			return Rect::default();
		}
		let (width, height) = self.painter.name_size(&self.item(at).name, at.home == Home::Desktop, scale, (stacked || open.is_some()).then_some(room.width()));
		let (width, height) = (width.min(room.width()), height.min(room.height()));
		Rect::new(if stacked { room.left + (room.width() - width) / 2 } else { room.left }, room.top, width, height)
	}

	/// 改名的输入框放在哪里。图标视图里先按一行算，打字时再变高。
	fn name_field(&self, at: At) -> Rect {
		let (room, px) = (self.name_room(at, None), |dip: f32| (dip * self.screens[at.screen].metrics.scale).round() as i32);
		if self.stacked(at) {
			// 分区里的占满格子，桌面上的和名称一样宽。
			let (left, right) = if at.home == Home::Desktop { (room.left, room.right) } else { (self.icon_area(at).left, self.icon_area(at).right) };
			return Rect { left, top: room.top - px(1.0), right, bottom: room.top + px(19.0) };
		}
		let middle = (room.top + room.bottom) / 2;
		Rect { left: room.left - px(4.0), top: middle - px(10.0), right: room.right, bottom: middle + px(10.0) }
	}

	fn can_rename(&self, at: At) -> bool {
		let item = self.item(at);
		if self.origin(at).is_some() { item.file } else { item.path.as_ref().and_then(|p| self.entry(p)).is_some_and(|e| e.can_rename) }
	}

	/// 桌面或者分区里第一个能改名的选中项。
	pub(super) fn rename_first(&mut self) -> Result<()> {
		if holds_disk(&self.chosen_paths()) {
			return Ok(());
		}
		let all = self.ordered();
		let found = all.into_iter().find(|&at| self.item(at).selected && self.can_rename(at));
		found.map_or(Ok(()), |at| self.begin_rename(at))
	}

	/// 在图标的名称上打开输入框，只选中扩展名之前的部分。
	pub(super) fn begin_rename(&mut self, at: At) -> Result<()> {
		let Some(path) = self.item(at).path.clone().filter(|_| self.can_rename(at)) else {
			return Ok(());
		};
		// 收起别的输入框以后，图标可能换了次序。
		self.leave_field();
		let Some(at) = self.find_item(&path) else {
			return Ok(());
		};
		if let Home::Fence(fence) = at.home
			&& self.screens[at.screen].fences[fence].collapsed
		{
			return Ok(());
		}
		(self.name_click, self.press) = (None, None);
		self.select(Some(at), false);
		self.focus = self.zone(at);
		self.lead = Some(path.clone());
		self.anchor.clone_from(&self.lead);
		self.reveal(at);
		let (name, folder) = (self.item(at).name.clone(), self.item(at).folder);
		let face = if at.home == Home::Desktop { &self.painter.faces().desktop } else { &self.painter.faces().fence };
		let look = Look { face: face.clone(), wraps: self.stacked(at), chosen: stem(&name, folder) };
		self.open_field(self.name_field(at), self.screens[at.screen].metrics.scale, &name, Purpose::Name(path), look)?;
		self.set_editing(at, true);
		Ok(())
	}

	/// 输入框开着的时候图标可能挪了地方，或者没了。
	fn follow_field(&mut self) -> Result<()> {
		let Some(Purpose::Name(path)) = self.field.as_ref().map(|f| f.purpose.clone()) else {
			return Ok(());
		};
		match self.find_item(&path) {
			Some(at) => {
				if !self.item(at).editing {
					self.set_editing(at, true);
				}
				let to = self.name_field(at);
				if let Some(field) = &mut self.field {
					field.follow(to);
				}
			}
			None => self.field = None,
		}
		Ok(())
	}

	/// 改名时不画原来的名称。
	pub(super) fn set_editing(&mut self, at: At, editing: bool) {
		self.mark(at, |item| item.editing = editing);
	}

	/// 改变一个图标的样子，不影响占的范围。
	pub(super) fn mark(&mut self, at: At, change: impl FnOnce(&mut Item)) {
		let s = &mut self.screens[at.screen];
		match at.home {
			Home::Desktop => {
				s.loose.mark(at.index, change);
				self.dirty = true;
			}
			Home::Fence(fence) => {
				change(&mut s.fences[fence].tab_mut().group.items[at.index]);
				let cell = self.cell(at.screen, fence, at.index);
				self.refresh(at.screen, fence, Some(&[cell]));
			}
		}
	}

	/// 输入框关了，`typed` 是写了什么，空的是放弃。
	pub(super) fn finish_rename(&mut self, path: &Path, typed: Option<&str>) -> Result<()> {
		let Some(at) = self.find_item(path) else {
			return Ok(());
		};
		self.set_editing(at, false);
		let item = self.item(at);
		let (shown, folder, file) = (item.name.clone(), item.folder, item.file);
		// 粘贴进来的可能有好几行。
		let typed = typed.and_then(|t| t.lines().next()).map(|t| t.trim().to_owned());
		let Some(typed) = typed.filter(|t| !t.is_empty() && *t != shown) else {
			return Ok(());
		};
		let path = path.to_owned();
		if !file {
			return self.operate(Task::Retitle { path, name: typed }, |app, _| {
				if let Some(desk) = &mut app.desk {
					desk.send(&agent::Command::Refresh);
				}
				Ok(())
			});
		}
		let name = file_name(&typed, &shown, &path, folder);
		if !allowed(&name) {
			return self.tell(text::rename_title(), text::rename_invalid_chars().to_owned());
		}
		let number = self.zone(at);
		self.operate(Task::Rename { path, name }, move |app, outcome| {
			if let Some((from, to)) = outcome.made.first() {
				app.file_renamed(number, from, to, &typed);
			}
			Ok(())
		})
	}

	/// 本程序给文件改了名：归属、次序、选中状态都留着，不用等列表更新。`shown` 是新的显示名称。
	fn file_renamed(&mut self, number: Option<usize>, from: &Path, to: &Path, shown: &str) {
		let key = fold(&from.to_string_lossy());
		let is_it = |i: &Item| i.path.as_ref().is_some_and(|p| fold(&p.to_string_lossy()) == key);
		for screen in &mut self.screens {
			screen.loose.rename(&key, to);
			for tab in screen.fences.iter_mut().flat_map(|f| &mut f.tabs) {
				for item in tab.all_mut().filter(|i| is_it(i)) {
					(item.path, item.lines) = (Some(to.to_owned()), 0);
					shown.clone_into(&mut item.name);
				}
			}
		}
		for known in [&mut self.lead, &mut self.anchor] {
			if known.as_ref().is_some_and(|p| fold(&p.to_string_lossy()) == key) {
				*known = Some(to.to_owned());
			}
		}
		if self.on_desktop(number) {
			let (from, to) = (from.to_string_lossy(), to.to_string_lossy());
			self.renamed(&from, &to);
			if let Some(desk) = &mut self.desk {
				desk.renames.push(Renamed { from: from.into_owned(), to: to.into_owned(), shown: shown.to_owned(), until: now() + CATCH_UP });
				if let Some(snapshot) = &mut desk.snapshot {
					snapshot.catch_up(&mut desk.renames, now());
				}
			}
			return self.lay_out();
		}
		let Some((screen, fence, tab)) = number.and_then(|n| self.find_tab(n)) else {
			return;
		};
		// 次序和置顶只记映射的文件夹自己的，不记子文件夹的。
		let own = self.screens[screen].fences[fence].tabs[tab].root.is_none();
		if let (Some(number), Some(from), Some(to), true) = (number, from.file_name(), to.file_name(), own) {
			self.change_settings(number, false, |own| own.rename_key(&from.to_string_lossy(), &to.to_string_lossy()));
		}
		self.screens[screen].reflow(&self.painter, fence);
		self.dirty = true;
	}

	/// 剪贴板一变就告诉第一个显示器的窗口。换过窗口要重新登记。
	pub(super) fn watch_clipboard(&mut self) {
		if self.isolated {
			return;
		}
		if let Err(error) = unsafe { AddClipboardFormatListener(self.screens[0].input) } {
			log(format_args!("看不到剪贴板的变化，剪切的图标不会变淡：{error}"));
		}
		self.clipboard_changed();
	}

	/// 剪贴板变了，剪切的文件要显示成半透明。
	pub(super) fn clipboard_changed(&mut self) {
		if self.isolated {
			return;
		}
		if !operate::clipboard_has_files() {
			return self.show_cut(HashSet::new());
		}
		// 内容可能要等放进去的程序现做，不占界面线程。
		if let Some(watcher) = &self.watcher {
			let reporter = watcher.reporter.clone();
			std::thread::spawn(move || _ = reporter.send(Update::Cut(operate::cut_files())));
		}
	}

	/// 这些文件显示成半透明，别的恢复。
	pub(super) fn show_cut(&mut self, cut: HashSet<String>) {
		if self.cut == cut {
			return;
		}
		self.cut = cut;
		for at in self.places() {
			let dim = self.is_cut(self.item(at));
			if self.item(at).dim != dim {
				self.mark(at, |item| item.dim = dim);
			}
		}
	}

	pub(super) fn is_cut(&self, item: &Item) -> bool {
		!self.cut.is_empty() && item.path.as_ref().is_some_and(|p| self.cut.contains(&fold(&p.to_string_lossy())))
	}
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn hidden_extensions_are_kept() {
		let name = |typed: &str, shown: &str, path: &str, folder| file_name(typed, shown, Path::new(path), folder);
		assert_eq!(name("新的", "旧的", "C:\\旧的.lnk", false), "新的.lnk");
		assert_eq!(name("新的.txt", "旧的.TXT", "C:\\旧的.txt", false), "新的.txt");
		// 显示着扩展名时可以改掉它。
		assert_eq!(name("新的", "旧的.txt", "C:\\旧的.txt", false), "新的");
		assert_eq!(name("新的", "旧的.v1", "C:\\旧的.v1", true), "新的");
	}

	#[test]
	fn names_with_reserved_characters_are_refused() {
		assert!(allowed("报告 (2).txt"));
		assert!(["a/b", "a:b", "a?", "a\tb", "\"a\""].iter().all(|n| !allowed(n)));
	}

	#[test]
	fn only_the_stem_is_selected() {
		assert_eq!(stem("报告.最终.txt", false), Some(5));
		assert_eq!(stem("报告.最终", true), None);
		assert_eq!(stem(".gitignore", false), None);
		assert_eq!(stem("𠮷.txt", false), Some(2));
	}
}
