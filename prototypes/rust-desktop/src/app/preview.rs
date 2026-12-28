//! 空格预览：从哪些文件里看、看到第几个、还能不能看。窗口开在单独的进程里，见 [`crate::viewer`]。
//! 规则与 WPF 版 `Services/PreviewController.cs` 一致。

use std::sync::mpsc::Sender;
use std::time::SystemTime;

use windows::Win32::UI::Input::KeyboardAndMouse::{KEYEVENTF_KEYUP, VK_NONAME, keybd_event};
use windows::Win32::UI::WindowsAndMessaging::AllowSetForegroundWindow;

use super::studio::tried;
use super::*;
use crate::launch::Opening;
use crate::scene::local_time;
use crate::settings::PreviewProvider;
use crate::skin::Faces;
use crate::text::Language;
use crate::ui::theme::is_dark;
use crate::viewer::look::Look;
use crate::viewer::{Said, Sent, Show, Start, Thing, moment};

/// 桌面上的图标不带大小和日期，隔这么久看一次文件变了没有。
const RECHECK: f64 = 1.0;

/// 预览的文件从哪里来。
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Origin {
	/// 哪个标签，空的是散放在桌面上的。
	tab: Option<usize>,
	/// 当时显示着哪个文件夹、筛选着什么，换了就不算了。
	folder: Option<PathBuf>,
	typed: Option<String>,
}

/// 开着的预览。
pub(super) struct Preview {
	number: u64,
	to: Sender<Sent>,
	/// 它的进程号。
	pub(super) process: u32,
	origin: Origin,
	/// 可以来回切换的文件，按显示的次序。
	paths: Vec<PathBuf>,
	at: usize,
	/// 告诉过它的。
	show: Show,
	look: Look,
	tool: PreviewProvider,
	/// 自己去查的大小和修改时间，和下次再查的时刻。
	facts: Facts,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Facts {
	size: u64,
	modified: Option<SystemTime>,
	due: f64,
}

impl Facts {
	fn read(path: &Path) -> Self {
		let found = std::fs::metadata(path).ok();
		Self { size: found.as_ref().map_or(0, std::fs::Metadata::len), modified: found.and_then(|f| f.modified().ok()), due: now() + RECHECK }
	}
}

impl App {
	/// 按了空格：开着就收起，没开就看选中的。
	pub(super) fn toggle_preview(&mut self) {
		if self.preview.is_some() {
			return self.close_preview(true);
		}
		// 还在找工具，再按一次是不看了。
		if self.seeking.take().is_some() {
			return;
		}
		let Some(tool) = self.desk.as_ref().map(|d| d.settings.preview()).filter(|&t| t != PreviewProvider::None) else {
			return;
		};
		if tool == PreviewProvider::BuiltIn {
			if let Some((origin, paths, at)) = self.preview_source() {
				self.open_preview(origin, paths, at);
			}
		} else if let Some((origin, files)) = self.preview_files() {
			self.ask_tool(origin, files);
		}
	}

	/// 选中的、能预览的全部文件，键盘正停着的排在最前面。
	pub(super) fn preview_files(&self) -> Option<(Origin, Vec<PathBuf>)> {
		let (origin, paths, at) = self.preview_source()?;
		let first = paths[at].clone();
		let chosen: Vec<PathBuf> = self.ordered().into_iter().filter(|&at| self.item(at).selected && self.previewable(at)).filter_map(|at| self.item(at).path.clone()).collect();
		Some((origin, std::iter::once(first.clone()).chain(chosen.into_iter().filter(|p| *p != first)).collect()))
	}

	/// 这个图标能不能预览。打了码的不能，不然一按空格就看见了。
	pub(super) fn previewable(&self, at: At) -> bool {
		let (item, mask) = (self.item(at), self.mask_at(at));
		item.file && !item.away && !item.editing && !mask.icons && !mask.names && item.path.as_ref().is_some_and(|p| p.is_absolute())
	}

	/// 键盘管着的分区或者桌面上选中的。只选了一个时能换到旁边的，选了几个时只在它们之间换。
	fn preview_source(&self) -> Option<(Origin, Vec<PathBuf>, usize)> {
		let mut all = self.ordered();
		if let Some(&At { screen, home: Home::Fence(fence), .. }) = all.first() {
			// 自由摆放时按看到的次序，先左右后上下。
			let cells = &self.screens[screen].fences[fence].flow.cells;
			all.sort_by_key(|at| cells.get(at.index).map_or((i32::MAX, 0), |c| (c.top, c.left)));
		}
		let chosen = |at: &&At| self.item(**at).selected;
		let several = all.iter().filter(chosen).count() > 1;
		if !all.iter().filter(chosen).any(|&at| self.previewable(at)) {
			return None;
		}
		let current = self.current(&all).map(|i| all[i]);
		let items: Vec<At> = all.into_iter().filter(|&at| self.previewable(at) && (!several || self.item(at).selected)).collect();
		let at = items.iter().position(|&at| Some(at) == current).or_else(|| items.iter().position(|&at| self.item(at).selected))?;
		let origin = self.origin_of(match items[at].home {
			Home::Fence(fence) => Some(self.screens[items[at].screen].fences[fence].tab().number),
			Home::Desktop => None,
		})?;
		Some((origin, items.iter().filter_map(|&at| self.item(at).path.clone()).collect(), at))
	}

	/// 这一处现在的样子，看不见了就没有。
	fn origin_of(&self, tab: Option<usize>) -> Option<Origin> {
		let Some(number) = tab else {
			return Some(Origin { tab, folder: None, typed: None });
		};
		let (screen, fence, index) = self.find_tab(number)?;
		let f = &self.screens[screen].fences[fence];
		let t = f.tab();
		(f.active == index && !f.collapsed && !t.sealed && !self.screens[screen].veiled()).then(|| Origin { tab, folder: t.group.folder.clone(), typed: t.typed.clone() })
	}

	/// 这个文件现在在哪里，不能再看了就没有。
	fn locate_preview(&self, origin: &Origin, path: &Path) -> Option<At> {
		if self.origin_of(origin.tab).as_ref() != Some(origin) {
			return None;
		}
		let is_it = |at: &At| self.item(*at).path.as_deref() == Some(path);
		let found = match origin.tab {
			Some(number) => {
				let (screen, fence, _) = self.find_tab(number)?;
				(0..self.screens[screen].fences[fence].items().len()).map(|index| At { screen, home: Home::Fence(fence), index }).find(is_it)
			}
			None => self.places().into_iter().filter(|at| at.home == Home::Desktop && !self.screens[at.screen].loose.hidden()).find(is_it),
		};
		found.filter(|&at| self.previewable(at))
	}

	/// 桌面上的图标平时不读大小和日期，用 `facts` 里查来的。
	fn thing(&mut self, at: At, facts: &Facts) -> Thing {
		let item = self.item(at);
		let path = item.path.clone().unwrap_or_default();
		let (title, folder) = (item.name.clone(), item.folder);
		let (size, modified) = if item.modified.is_some() { (item.size, item.modified) } else { (facts.size, facts.modified) };
		let kind = self.kind_of(&path, folder);
		Thing {
			name: path.file_name().unwrap_or_default().to_string_lossy().into_owned(),
			path: path.to_string_lossy().into_owned(),
			title,
			folder,
			size,
			stamp: modified.and_then(|m| m.duration_since(SystemTime::UNIX_EPOCH).ok()).map_or(0, |d| d.as_nanos() as u64),
			modified: modified.map(local_time).unwrap_or_default(),
			kind,
		}
	}

	fn preview_look(&self, origin: &Origin) -> Option<Look> {
		let desk = self.desk.as_ref()?;
		// 编辑器里正调着的材质也算上。
		let all = tried(self.trial.as_ref(), None, &desk.settings);
		let own = origin.tab.and_then(|n| self.settings_of(n)).and_then(|own| all.fences.iter().find(|f| f.id == own.id));
		let faces = Faces::new(&all, &self.ambience.font, self.ambience.text_scale);
		let ways = (is_dark(), self.may_mirror(), self.ambience.animations);
		Some(Look::new(&all, own, &desk.theme.around, ways, &faces, self.ambience.text_scale))
	}

	fn open_preview(&mut self, origin: Origin, paths: Vec<PathBuf>, at: usize) {
		let (Some(place), Some(look)) = (self.locate_preview(&origin, &paths[at]), self.preview_look(&origin)) else {
			return;
		};
		let facts = Facts::read(&paths[at]);
		let show = Show { thing: self.thing(place, &facts), at, total: paths.len() };
		let screen = &self.screens[place.screen];
		let (work, scale) = (screen.work, screen.metrics.scale);
		let (Some(desk), Some(watcher)) = (&self.desk, &self.watcher) else {
			return;
		};
		let back = unsafe { GetForegroundWindow() };
		let start = Start {
			show: show.clone(),
			look: look.clone(),
			hidden: desk.settings.show_hidden_files,
			english: text::language() == Language::English,
			work,
			scale,
			back: back.0 as isize,
			pressed: moment(),
			sandbox: self.isolated,
		};
		self.previews += 1;
		let (number, tool) = (self.previews, desk.settings.preview());
		if !self.isolated {
			// 桌面在前台时按的键不算本程序的，发一个没人用的键才有权把前台交给预览。
			unsafe { keybd_event(VK_NONAME.0 as u8, 0, KEYEVENTF_KEYUP, 0) };
		}
		match jobs::converse("--preview", watcher.reporter.clone(), move |said| Update::Preview(number, said)) {
			Ok((to, process)) => {
				let _ = unsafe { AllowSetForegroundWindow(process) };
				let _ = to.send(Sent::Start(Box::new(start)));
				self.preview = Some(Preview { number, to, process, origin, paths, at, show, look, tool, facts });
			}
			Err(error) => log(format_args!("打不开预览窗口：{error}")),
		}
	}

	/// 收起预览，`back` 是把前台还给原来的窗口。
	pub(super) fn close_preview(&mut self, back: bool) {
		if let Some(preview) = self.preview.take() {
			let _ = preview.to.send(Sent::Close(back));
		}
	}

	/// 自动检查时对预览说一句话。
	pub(super) fn tell_preview(&self, sent: Sent) {
		if let Some(preview) = &self.preview {
			let _ = preview.to.send(sent);
		}
	}

	/// 预览的文件是从这个分区里打开的。
	pub(super) fn previewing(&self, screen: usize, fence: usize) -> bool {
		self.preview.as_ref().and_then(|p| p.origin.tab).is_some_and(|number| self.screens[screen].fences[fence].tabs.iter().any(|t| t.number == number))
	}

	/// 看着的文件变了就告诉它，不能再看了就收起。返回下次要查的时刻。
	pub(super) fn tend_preview(&mut self) -> Option<f64> {
		let mut preview = self.preview.take()?;
		let path = preview.paths[preview.at].clone();
		let place = self.locate_preview(&preview.origin, &path).filter(|_| self.desk.as_ref().is_some_and(|d| d.settings.preview() == preview.tool));
		let Some((place, look)) = place.zip(self.preview_look(&preview.origin)) else {
			let _ = preview.to.send(Sent::Close(false));
			return None;
		};
		let loose = self.item(place).modified.is_none();
		if loose && now() >= preview.facts.due {
			preview.facts = Facts::read(&path);
		}
		let show = Show { thing: self.thing(place, &preview.facts), at: preview.at, total: preview.paths.len() };
		if show != preview.show {
			preview.show = show.clone();
			let _ = preview.to.send(Sent::Show(show));
		}
		if look != preview.look {
			preview.look = look.clone();
			let _ = preview.to.send(Sent::Look(look));
		}
		let due = loose.then_some(preview.facts.due);
		self.preview = Some(preview);
		due
	}

	pub(super) fn preview_said(&mut self, number: u64, said: Option<Said>) -> Result<()> {
		if self.preview.as_ref().is_none_or(|p| p.number != number) {
			return Ok(());
		}
		match said {
			// 没说收起就没了，是进程出了问题。
			Some(Said::Gone) | None => self.preview = None,
			Some(Said::Go(step)) => self.turn_preview(step),
			Some(Said::Open) => {
				if let Some(preview) = self.preview.take() {
					let _ = preview.to.send(Sent::Close(false));
					if let Some(at) = self.locate_preview(&preview.origin, &preview.paths[preview.at]) {
						return self.open(at);
					}
				}
			}
			Some(Said::OpenEntry(path)) => {
				let Some(preview) = self.preview.take_if(|p| within(&p.paths[p.at], &path)) else {
					return Ok(());
				};
				let _ = preview.to.send(Sent::Close(false));
				let path = PathBuf::from(path);
				let name = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
				self.hand_over_to_explorer(vec![Opening { name, path, folder: false, searched: None }]);
			}
			Some(Said::Probed(answer) | Said::Copied(answer)) => {
				if answer.starts_with("失败") {
					log(format_args!("预览窗口：{answer}"));
				}
				self.replies.push(answer);
			}
		}
		Ok(())
	}

	/// 换到旁边的一个，跳过已经没了的。
	fn turn_preview(&mut self, step: i32) {
		let Some(mut preview) = self.preview.take() else {
			return;
		};
		let mut at = preview.at;
		while let Some(next) = at.checked_add_signed(step.signum() as isize).filter(|&n| n < preview.paths.len() && step != 0) {
			at = next;
			if self.locate_preview(&preview.origin, &preview.paths[at]).is_some() {
				(preview.at, preview.facts) = (at, Facts::default());
				break;
			}
		}
		self.preview = Some(preview);
		self.tend_preview();
	}
}

/// `path` 在文件夹 `root` 里面。
fn within(root: &Path, path: &str) -> bool {
	let mut root = root.to_string_lossy().trim_end_matches('\\').to_owned();
	root.push('\\');
	path.get(..root.len()).is_some_and(|start| text::same(start, &root)) && !path[root.len()..].split('\\').any(|part| part == "..")
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn only_files_inside_the_folder_are_opened() {
		let root = Path::new("D:\\资料\\合同");
		assert!(within(root, "D:\\资料\\合同\\甲.pdf"));
		assert!(within(root, "d:\\资料\\合同\\里面\\乙.txt"));
		assert!(within(Path::new("D:\\"), "D:\\甲.pdf"));
		assert!(!within(root, "D:\\资料\\合同二\\甲.pdf"));
		assert!(!within(root, "D:\\资料\\合同"));
		assert!(!within(root, "D:\\资料\\合同\\..\\甲.pdf"));
		assert!(!within(root, ""));
	}
}
