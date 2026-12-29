//! 新建、删除分区，拆开和调换标签，换映射的文件夹。规则与 WPF 版 `Services/FenceManager.cs` 一致。

use windows::Win32::System::Com::CoTaskMemFree;
use windows::Win32::UI::Shell::{FOLDERID_Documents, FOLDERID_Downloads, KF_FLAG_DEFAULT, SHGetKnownFolderPath};
use windows::core::GUID;

use super::desk::tab_of;
use super::studio::tried;
use super::*;
use crate::files::Request;
use crate::placement::{auto_edge, free_slot, free_spot};
use crate::settings::rules::SmartFilter;
use crate::settings::store::BackupReason;
use crate::settings::{AppSettings, FenceSettings};
use crate::text::{self, fold};

/// 新建哪一种分区。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Fresh {
	Empty,
	/// 映射一个文件夹，先让用户选。
	Folder,
	/// 按第几个模板建智能分区。
	Smart(usize),
	/// 自己填智能分区的条件。
	Custom,
}

/// 智能分区的模板：来源文件夹和筛选条件。
pub(super) struct Template {
	pub(super) title: fn() -> &'static str,
	folder: GUID,
	days: Option<i32>,
	megabytes: Option<f64>,
	extensions: &'static str,
}

pub(super) const TEMPLATES: [Template; 5] = [
	Template { title: text::template_recent_downloads, folder: FOLDERID_Downloads, days: Some(7), megabytes: None, extensions: "" },
	Template { title: text::template_large_downloads, folder: FOLDERID_Downloads, days: None, megabytes: Some(1024.0), extensions: "" },
	Template { title: text::template_installers, folder: FOLDERID_Downloads, days: None, megabytes: None, extensions: ".exe; .msi; .msix; .appx; .msixbundle" },
	Template { title: text::template_archives, folder: FOLDERID_Downloads, days: None, megabytes: None, extensions: ".zip; .rar; .7z; .tar; .gz; .xz; .iso" },
	Template {
		title: text::template_recent_documents,
		folder: FOLDERID_Documents,
		days: Some(30),
		megabytes: None,
		extensions: ".doc; .docx; .xls; .xlsx; .ppt; .pptx; .pdf; .txt; .md; .wps; .et; .dps",
	},
];

/// 重名时在后面加上「 2」「 3」。
pub(super) fn unique_title(settings: &AppSettings, base: &str) -> String {
	let taken = |title: &String| settings.fences.iter().any(|f| f.title == *title);
	std::iter::once(base.to_owned()).chain((2..).map(|i| format!("{base} {i}"))).find(|t| !taken(t)).expect("编号用不完")
}

/// 用文件夹的名称作标题，盘符根目录没有名称，用完整路径。
pub(super) fn folder_title(folder: &str) -> String {
	Path::new(folder).file_name().map_or_else(|| folder.to_owned(), |n| n.to_string_lossy().into_owned())
}

fn same_folder(a: &str, b: &str) -> bool {
	let clean = |p: &str| fold(p.trim_end_matches(['\\', '/']));
	clean(a) == clean(b)
}

pub(super) fn known_folder(id: &GUID) -> Result<PathBuf> {
	unsafe {
		let path = SHGetKnownFolderPath(id, KF_FLAG_DEFAULT, None)?;
		let text = path.to_string();
		CoTaskMemFree(Some(path.0.cast()));
		text.map(PathBuf::from).map_err(|_| Error::from(windows::Win32::Foundation::E_UNEXPECTED))
	}
}

impl App {
	pub(super) fn new_fence(&mut self, fresh: Fresh, near: usize, at: Option<Rect>) -> Result<()> {
		let Some(desk) = &self.desk else {
			return Ok(());
		};
		match fresh {
			Fresh::Empty => {
				let title = unique_title(&desk.settings, text::new_fence_title());
				let number = self.create_fence(FenceSettings { title, ..Default::default() }, near, at)?;
				self.edit_title(number)
			}
			Fresh::Folder => {
				let question = Question::Folder { title: text::pick_portal_folder().to_owned(), start: None };
				self.ask(question, move |app, answer| {
					let Answer::Folder(folder) = answer else {
						return Ok(());
					};
					if !app.can_map(text::new_portal_fence_title(), &folder, None)? {
						return Ok(());
					}
					let settings = &app.desk.as_ref().expect("新建时就有").settings;
					let title = unique_title(settings, &folder_title(&folder));
					app.create_fence(FenceSettings { title, is_portal: true, folder_path: folder, ..Default::default() }, near, at).map(|_| ())
				})
			}
			Fresh::Custom => self.ask_smart(near, at, None),
			Fresh::Smart(index) => {
				let template = &TEMPLATES[index];
				let folder = match known_folder(&template.folder) {
					Ok(folder) => folder,
					Err(error) => return self.tell(text::new_smart_fence_title(), text::smart_source_unavailable(&error.message())),
				};
				let folder_path = folder.to_string_lossy().into_owned();
				if !folder.is_dir() {
					return self.tell(text::new_smart_fence_title(), text::smart_source_missing(&folder_path));
				}
				let title = unique_title(&desk.settings, (template.title)());
				let filter = SmartFilter { modified_within_days: template.days, min_size_mb: template.megabytes, extensions: template.extensions.to_owned(), ..Default::default() };
				log(format_args!("新建智能分区「{title}」：{}", filter.describe()));
				self.create_fence(FenceSettings { title, is_portal: true, folder_path, smart: Some(filter), ..Default::default() }, near, at).map(|_| ())
			}
		}
	}

	/// 建一个分区，放在第 `near` 个显示器的空地上，指定了位置就放在那里，压住别的分区时挪到旁边。返回标签的编号。
	pub(super) fn create_fence(&mut self, mut settings: FenceSettings, near: usize, at: Option<Rect>) -> Result<usize> {
		self.forget_pointer();
		// 新建的分区要让用户看到。
		self.unveil_fences();
		// 填条件的时候显示器可能拔掉了。
		let (near, at) = if near < self.screens.len() { (near, at) } else { (0, None) };
		let s = &self.screens[near];
		let others: Vec<Rect> = s.fences.iter().map(|f| f.settled(&s.metrics)).collect();
		let bounds = match at {
			Some(rect) => free_spot(rect, &others, s.work, s.metrics.gap).unwrap_or(rect),
			None => free_slot(s.work, s.metrics.scale, &others),
		};
		(settings.x, settings.y, settings.width, settings.height) = (bounds.left, bounds.top, bounds.width(), bounds.height());
		settings.layout_dpi = (s.metrics.scale * 96.0).round() as i32;
		settings.roll_edge = auto_edge(bounds, s.work, s.metrics.scale);
		let number = self.numbers;
		self.numbers += 1;
		let desk = self.desk.as_mut().expect("没有配置时不能新建");
		let tab = tab_of(&desk.theme, &tried(self.trial.as_ref(), self.icons.trial.as_ref(), &desk.settings), &settings, number);
		log(format_args!("新建分区「{}」，在 {bounds:?}", settings.title));
		desk.settings.fences.push(settings);
		desk.save_soon();
		let fence = self.screens[near].add(&self.gpu, &self.painter, Plan { tabs: vec![tab], active: 0, bounds, rolled_up: false, locked: false })?;
		self.screens[near].fences[fence].motion.birth(now());
		self.watch_again(near, fence, 0);
		self.lay_out();
		Ok(number)
	}

	/// 这个文件夹能不能映射，不能时告诉用户为什么。`except` 是正在换文件夹的分区。
	fn can_map(&mut self, title: &str, folder: &str, except: Option<&str>) -> Result<bool> {
		let desk = self.desk.as_ref().expect("没有配置时不会来");
		if desk.folders.iter().any(|d| same_folder(&d.to_string_lossy(), folder)) {
			self.tell(title, text::no_desktop_portal().to_owned())?;
			return Ok(false);
		}
		// 智能分区只显示一部分，和映射同一个文件夹的不冲突。
		let used = desk.settings.fences.iter().any(|f| f.is_portal && f.smart.is_none() && Some(f.id.as_str()) != except && same_folder(&f.folder_path, folder));
		if used {
			self.tell(title, text::folder_already_mapped().to_owned())?;
		}
		Ok(!used)
	}

	/// 把文件夹各建成一个映射分区，名称用文件夹名。已经映射过的不重复建，让用户看到那个分区并提示。
	pub(super) fn map_folders(&mut self, folders: &[PathBuf]) -> Result<()> {
		let title = text::map_to_zone();
		let mut others = Vec::new();
		for folder in folders {
			let path = folder.to_string_lossy().into_owned();
			if !folder.is_dir() {
				others.push(path);
				continue;
			}
			let Some(desk) = &self.desk else {
				return Ok(());
			};
			let known = desk.settings.fences.iter().find(|f| f.is_portal && f.smart.is_none() && same_folder(&f.folder_path, &path)).map(|f| (f.id.clone(), f.title.clone()));
			if let Some((id, name)) = known {
				let found = self.tabs().find(|t| t.group.id == id).map(|t| t.number);
				found.map_or(Ok(()), |number| self.locate_fence(number))?;
				self.tell(title, text::already_mapped(&path, &name))?;
			} else if self.can_map(title, &path, None)? {
				let settings = &self.desk.as_ref().expect("刚看过").settings;
				let title = unique_title(settings, &folder_title(&path));
				self.create_fence(FenceSettings { title, is_portal: true, folder_path: path, ..Default::default() }, 0, None)?;
			}
		}
		if others.is_empty() { Ok(()) } else { self.tell(title, text::map_not_folders(&others.join("\n"))) }
	}

	/// 让用户看到这个标签：没在显示的切过去，再提到别的分区上面。
	pub(super) fn locate_fence(&mut self, number: usize) -> Result<()> {
		self.unveil_fences();
		if let Some((screen, fence, tab)) = self.find_tab(number) {
			self.switch_tab(screen, fence, tab);
			self.screens[screen].bring_to_front(fence)?;
			self.dirty = true;
		}
		Ok(())
	}

	pub(super) fn change_folder(&mut self, number: usize) -> Result<()> {
		let Some(own) = self.settings_of(number) else {
			return Ok(());
		};
		let (id, before) = (own.id.clone(), own.folder_path.clone());
		let question = Question::Folder { title: text::pick_new_portal_folder().to_owned(), start: Some(before.clone()) };
		self.ask(question, move |app, answer| {
			let Answer::Folder(folder) = answer else {
				return Ok(());
			};
			if !same_folder(&folder, &before) && app.can_map(text::change_portal_folder_title(), &folder, Some(&id))? {
				app.change_settings(number, false, |own| own.folder_path.clone_from(&folder));
				app.restyle();
			}
			Ok(())
		})
	}

	pub(super) fn delete_fence(&mut self, number: usize) -> Result<()> {
		let Some(own) = self.settings_of(number) else {
			return Ok(());
		};
		let question = Question::Message {
			title: text::delete_fence_title().to_owned(),
			text: text::delete_fence_confirm(&own.title, own.is_portal),
			buttons: vec![text::delete().to_owned(), text::cancel().to_owned()],
			probe: false,
		};
		self.ask(question, move |app, answer| if answer == Answer::Button(0) { app.remove_fence(number) } else { Ok(()) })
	}

	/// 先备份再删。备份写不成就不删。
	fn remove_fence(&mut self, number: usize) -> Result<()> {
		let (Some((screen, fence, tab)), Some(desk)) = (self.find_tab(number), &self.desk) else {
			return Ok(());
		};
		if let Err(error) = desk.back_up(BackupReason::DeleteFence) {
			let folder = desk.store_folder().display().to_string();
			return self.tell(text::delete_fence_title(), text::backup_failed_stopped(&text::reason(&error), &folder));
		}
		self.drop_panels(number);
		// 起点要在拿走分区之前取。
		let (homing, whole) = (self.lift_icons(number), self.screens[screen].fences[fence].visible());
		self.forget_pointer();
		self.leave_field();
		(self.press, self.target, self.entered, self.drag, self.tab_drag) = (None, None, None, None, None);
		let s = &mut self.screens[screen];
		let gone = if s.fences[fence].tabs.len() > 1 {
			s.take_tab(&self.painter, fence, tab)
		} else {
			s.leave_shell(&self.gpu, fence, now())?;
			s.remove(&self.gpu, &self.painter, fence)?.pop().expect("至少有一个标签")
		};
		if gone.group.folder.is_some()
			&& let Some(watcher) = &mut self.watcher
		{
			watcher.ask(Request::Forget(number));
		}
		let desk = self.desk.as_mut().expect("刚看过");
		let id = &gone.group.id;
		desk.settings.fences.retain(|f| f.id != *id);
		desk.settings.rules.iter_mut().filter(|r| r.fence_id.as_ref() == Some(id)).for_each(|r| r.fence_id = None);
		desk.save_soon();
		log(format_args!("删除分区「{}」", gone.group.title));
		self.keep_layout();
		self.lay_out();
		self.fly_home(homing, whole)
	}

	pub(super) fn move_tab(&mut self, number: usize, to: usize) {
		let Some((screen, fence, tab)) = self.find_tab(number) else {
			return;
		};
		let s = &mut self.screens[screen];
		let to = to.min(s.fences[fence].tabs.len() - 1);
		s.fences[fence].move_tab(tab, to);
		s.reflow(&self.painter, fence);
		self.dirty = true;
		self.update_hover();
		self.keep_layout();
	}

	/// 拆成独立的分区，放在原来那组的右边，避开别的分区。
	pub(super) fn detach_tab(&mut self, number: usize) -> Result<()> {
		let Some((screen, fence, tab)) = self.find_tab(number) else {
			return Ok(());
		};
		let s = &self.screens[screen];
		let (from, work, gap) = (s.fences[fence].resting(), s.work, s.metrics.gap);
		if s.fences[fence].tabs.len() < 2 {
			return Ok(());
		}
		let left = (from.right + gap).min(work.right - from.width()).max(work.left);
		let bounds = from.offset(left - from.left, 0);
		let shown = self.footprint(screen, fence, bounds);
		let others: Vec<Rect> = s.fences.iter().map(|f| f.settled(&s.metrics)).collect();
		let spot = free_spot(shown, &others, work, gap).unwrap_or(shown);
		let bounds = bounds.offset(spot.left - shown.left, spot.top - shown.top);
		self.forget_pointer();
		let s = &mut self.screens[screen];
		let new = s.detach(&self.gpu, &self.painter, fence, tab, bounds)?;
		s.fences[new].motion.birth(now());
		// 和原来那组之间拉出一道液桥，马上断开。
		s.link(&self.gpu, new, s.fences[fence].visible(), now())?;
		s.unlink(now());
		self.dirty = true;
		self.keep_layout();
		Ok(())
	}

	/// 重新读一个标签的内容，图标和名称都重新取。
	pub(super) fn refresh_fence(&mut self, number: usize) {
		let Some((screen, fence, tab)) = self.find_tab(number) else {
			return;
		};
		if self.screens[screen].fences[fence].tabs[tab].group.desktop {
			return self.refresh_desktop(screen, fence, tab);
		}
		if let Some(watcher) = &mut self.watcher {
			watcher.ask(Request::Forget(number));
		}
		self.watch_again(screen, fence, tab);
	}
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn titles_do_not_repeat() {
		let mut settings = AppSettings::default();
		let named = |title: &str| FenceSettings { title: title.to_owned(), ..Default::default() };
		assert_eq!(unique_title(&settings, "下载"), "下载");
		settings.fences = vec![named("下载"), named("下载 2")];
		assert_eq!(unique_title(&settings, "下载"), "下载 3");
	}

	#[test]
	fn folders_are_compared_without_case_and_separator() {
		assert!(same_folder("C:\\Work\\", "c:\\work"));
		assert!(!same_folder("C:\\Work\\A", "C:\\Work"));
		assert_eq!([folder_title("C:\\甲\\乙"), folder_title("D:\\")], ["乙", "D:\\"]);
	}
}
