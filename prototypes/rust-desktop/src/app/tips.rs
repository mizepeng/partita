//! 悬停提示：鼠标停在图标、标题、标签和标题栏的按钮上一会儿，显示它是什么。内容和停多久与 WPF 版的 `ToolTip` 一致。

use super::*;
use crate::files::kind_key;
use crate::tip::Tip;

/// 停在图标上、标签上和别的东西上各要多久，秒。
const ITEM: f64 = 0.7;
const TAB: f64 = 0.9;
const OTHER: f64 = 1.0;
/// 上一个提示刚收起不到这么久，换到别的上面就马上显示。标签之间不算，不然挨个扫过去一直有提示。
const BETWEEN: f64 = 0.1;

/// 有提示的东西。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Topic {
	Item(At),
	Part(usize, usize, Spot),
	/// 没有合并的分区的标题。
	Title(usize, usize),
}

#[derive(Default)]
pub(super) struct Tips {
	window: Option<Tip>,
	/// 鼠标停在什么上面，到什么时候显示。
	topic: Option<(Topic, f64)>,
	/// 正显示着，那时鼠标在哪里。
	shown: Option<Point>,
	/// 点过、按过键以后，鼠标换到别的上面以前不再显示。
	hushed: bool,
	closed: f64,
	/// 问到了类型的名称，显示着的要换。
	stale: bool,
	/// 正显示的文字。
	text: String,
}

impl Tips {
	fn hide(&mut self) {
		if self.shown.take().is_some() {
			self.closed = now();
			self.text.clear();
			if let Some(window) = &self.window {
				window.hide();
			}
		}
	}

	/// 问到了一种类型的名称。
	pub(super) const fn learn(&mut self) {
		self.stale = true;
	}

	/// 存成图片。检查用。
	pub(super) fn save(&self, path: &Path) -> Result<()> {
		self.window.as_ref().map_or(Ok(()), |w| w.save(path))
	}

	/// 正显示的文字，没有显示时是空的。检查用。
	pub(super) fn text(&self) -> &str {
		if self.window.as_ref().is_some_and(Tip::visible) { &self.text } else { "" }
	}
}

impl App {
	/// 鼠标按下、按了键：收起提示，换到别的上面以前不再显示。
	pub(super) fn hush(&mut self) {
		self.tips.hide();
		self.tips.hushed = true;
	}

	/// 鼠标停在哪个有提示的东西上。
	fn topic(&self) -> Option<Topic> {
		let busy = self.drag.is_some() || self.tab_drag.is_some() || self.band.is_some() || self.field.is_some() || self.popped.is_some() || self.entered.is_some() || self.dragging_out || self.grip.is_some();
		let (window, point) = self.pointer.filter(|_| !busy)?;
		match self.under(window, point) {
			Some(Under::Item(at)) => return Some(Topic::Item(at)),
			Some(Under::Part(screen, fence, spot)) => {
				let told = matches!(spot, Spot::Tab(_) | Spot::Lock(_) | Spot::Button(_) | Spot::Crumb(_));
				return told.then_some(Topic::Part(screen, fence, spot));
			}
			None => {}
		}
		let (screen, Hit::Title(fence)) = self.hit(window, point)? else {
			return None;
		};
		let s = &self.screens[screen];
		let f = &s.fences[fence];
		let local = f.shape(&s.metrics).local(point);
		if let Some(last) = f.crumbs.last() {
			// 路径里现在所在的这一级点不了，也有提示。
			return last.area.contains(local).then_some(Topic::Part(screen, fence, Spot::Crumb(f.crumbs.len() - 1)));
		}
		self.painter.title_face(&s.frame(fence), f.tab(), f.locked).contains(local).then_some(Topic::Title(screen, fence))
	}

	/// 标题栏上的按钮叫什么。
	pub(super) fn button_name(button: Button, rolled_up: bool) -> &'static str {
		match button {
			Button::Filter => text::filter_tip(),
			Button::Roll => text::roll_tip(rolled_up),
			Button::Menu => text::fence_menu_tip(),
			Button::Back => text::back_tip(),
		}
	}

	/// 提示里写什么，空的是不提示。名称或者标题打了码时也不提示。
	fn tip_text(&mut self, topic: Topic) -> Option<String> {
		match topic {
			Topic::Item(at) => {
				let item = self.item(at);
				if item.away || item.editing || self.mask_at(at).item(true, false).names {
					return None;
				}
				let (name, file, folder, details) = (item.name.clone(), item.file, item.folder, item.details());
				if !file {
					return Some(name);
				}
				let path = item.path.clone()?;
				let [mut modified, _, mut size] = details;
				if modified.is_empty()
					&& let Ok(facts) = std::fs::metadata(&path)
				{
					// 桌面上的图标平时不读日期和大小。
					let read = Item { file, folder, size: facts.len(), modified: facts.modified().ok(), ..Default::default() };
					[modified, _, size] = read.details();
				}
				let kind = self.kind_of(&path, folder);
				Some(text::item_tip(&name, &kind, &size, &modified))
			}
			Topic::Title(screen, fence) => {
				let f = &self.screens[screen].fences[fence];
				let tab = f.tab();
				let folder = tab.group.folder.as_ref().filter(|_| tab.mask.blurred_title(f.bared).is_none())?.to_string_lossy().into_owned();
				let smart = self.settings_of(tab.number).and_then(|own| own.smart.as_ref()).filter(|_| tab.smart);
				Some(smart.map_or_else(|| folder.clone(), |filter| format!("{folder}\n{}", filter.describe())))
			}
			Topic::Part(screen, fence, spot) => {
				let f = &self.screens[screen].fences[fence];
				let plain = |tab: &Tab, shown: bool| tab.mask.blurred_title(shown).is_none();
				match spot {
					Spot::Tab(tab) => f.tabs.get(tab).filter(|t| plain(t, true)).map(|t| text::tab_tip(&t.group.title)),
					Spot::Lock(tab) => f.tabs.get(tab).map(|t| text::lock::lock_tip(t.sealed).to_owned()),
					Spot::Crumb(index) => f.crumbs.get(index).filter(|_| plain(f.tab(), f.bared)).and_then(|c| c.to.as_ref().or(f.tab().group.folder.as_ref())).map(|p| p.to_string_lossy().into_owned()),
					Spot::Button(button) => Some(
						Self::button_name(button, f.rolled_up).to_owned(),
					),
					Spot::Column(_) | Spot::Divider(_) | Spot::Thumb | Spot::Item(_) => None,
				}
			}
		}
	}

	/// 文件类型的名称，还没问过的先去问，问到以后提示跟着换。
	pub(super) fn kind_of(&mut self, path: &Path, folder: bool) -> String {
		let key = kind_key(path, folder);
		if let Some(name) = self.kinds.get(&key) {
			return name.as_ref().map_or_else(String::new, |n| n.text.clone());
		}
		if let Some(watcher) = &mut self.watcher {
			self.kinds.insert(key.clone(), None);
			watcher.ask(files::Request::Kinds(vec![key]));
		}
		String::new()
	}

	/// 按鼠标停在哪里显示或者收起提示。返回下次要看的时刻。
	pub(super) fn tend_tips(&mut self) -> Option<f64> {
		let at = now();
		let topic = self.topic();
		if topic != self.tips.topic.map(|t| t.0) {
			self.tips.hide();
			self.tips.hushed = false;
			let quick = at - self.tips.closed < BETWEEN;
			self.tips.topic = topic.map(|topic| {
				let wait = match topic {
					Topic::Part(_, _, Spot::Tab(_)) => TAB,
					_ if quick => 0.0,
					Topic::Item(_) => ITEM,
					_ => OTHER,
				};
				(topic, at + wait)
			});
			// 先问好类型，显示的时候就有了。
			if let Some(topic @ Topic::Item(_)) = topic {
				self.tip_text(topic);
			}
		}
		let (topic, due) = self.tips.topic.filter(|_| !self.tips.hushed)?;
		let (_, point) = self.pointer?;
		let shown = self.tips.shown;
		if let (Some(before), Topic::Part(_, _, Spot::Tab(_))) = (shown, topic)
			&& before != point
		{
			// 盖在标签旁边，挡着看别的标签和内容，一动就收起。
			self.hush();
			return None;
		}
		if shown.is_none() && at < due {
			return Some(due);
		}
		if shown.is_some() && !std::mem::take(&mut self.tips.stale) {
			return None;
		}
		let Some(words) = self.tip_text(topic) else {
			self.hush();
			return None;
		};
		if self.tips.window.is_none() {
			match Tip::new() {
				Ok(window) => self.tips.window = Some(window),
				Err(error) => log(format_args!("建不了悬停提示的窗口：{error}")),
			}
		}
		let place = shown.unwrap_or(point);
		if let Some(Err(error)) = self.tips.window.as_ref().map(|w| w.show(&words, place)) {
			log(format_args!("显示不了悬停提示：{error}"));
		}
		(self.tips.shown, self.tips.text) = (Some(place), words);
		None
	}
}
