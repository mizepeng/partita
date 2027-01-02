//! 速览里弹出的搜索框：没输入时列出常用的和全部图标，输入以后马上找桌面图标，本机文件的结果晚一点补上。
//!
//! 规则与 WPF 版 `SearchWindow` 一致。它是主程序里的一个窗口，开着的时候才占内存。

use std::collections::HashSet;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::rc::Rc;

use windows::Win32::Graphics::Direct2D::Common::D2D_RECT_F;
use windows::Win32::Graphics::Direct2D::ID2D1Bitmap1;
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::Input::KeyboardAndMouse::{VIRTUAL_KEY, VK_DOWN, VK_ESCAPE, VK_RETURN, VK_TAB, VK_UP};

use super::*;
use crate::privacy::Mask;
use crate::search::{Found, Subject, desktop, highlights, short_folder, split};
use crate::text::settings as t;
use crate::ui::theme::{Palette, Tone, argb};
use crate::ui::window::{Stroke, focus_on, reveal};
use crate::ui::{self, Align, Back, Kind, Node, Span, Words, column, field, glyph, press, row, scroll, sketch, space, text as words};

/// 常用的最多列几个，没输入时一共最多列几行。
const FREQUENT: usize = 4;
const BROWSE: usize = 10;

/// 连影子一共多宽，和四周留给影子的宽度，DIP。
pub(super) const WIDTH: f32 = 672.0;
pub(super) const EDGE: f32 = 16.0;

/// 输入框的名字，焦点一直在它上面。
pub(super) const QUERY: &str = "搜索";

/// 搜索框对主程序说的。
#[derive(Clone, Debug, PartialEq)]
pub(super) enum Told {
	/// 打开这个图标。
	Open(String),
	/// 打开搜到的一个文件，或者只在资源管理器里找到它。
	File { path: String, locate: bool },
	/// 输入的文字变了。
	Typed,
	/// 用户按了键或者鼠标到了它上面，它该在最前面。
	Used,
	/// 切到了别的窗口。
	Left,
	/// 按了 Esc。
	Closed,
}

/// 告诉主程序一件事。窗口的消息可能是系统直接送来的，要叫醒主循环。
fn tell(told: Told) {
	EVENTS.with_borrow_mut(|events| events.push_back(Event::Searched(told)));
	let _ = unsafe { PostThreadMessageW(GetCurrentThreadId(), WM_NULL, WPARAM(0), LPARAM(0)) };
}

/// 桌面上可以搜的一个图标。
pub(super) struct Candidate {
	pub(super) subject: Subject,
	/// 它在哪里，分区的标题或者桌面。
	pub(super) place: String,
	/// 在设了密码的分区里，没输入时不列出来。
	pub(super) locked: bool,
	/// 图标在大图里的哪一块。
	pub(super) icon: Option<(ID2D1Bitmap1, D2D_RECT_F)>,
	/// 隐私模式里怎么打码，和图标的主色。
	pub(super) mask: Mask,
	pub(super) tint: [f32; 3],
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Group {
	Frequent,
	All,
	Desktop,
	Files,
}

#[derive(Clone, Debug, PartialEq)]
enum Line {
	/// 分类标题，后一项是折叠了几个。
	Head(Group, usize),
	/// 第几个候选图标。
	Icon(Group, usize),
	/// 第几个文件。
	File(usize),
}

/// 搜文件搜得怎么样了。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum Files {
	/// 没有开，或者用不了。
	#[default]
	Off,
	/// 可以搜文件。
	Ready,
	/// 正在搜。
	Waiting,
	/// 正在建索引，建好了自动列出文件。
	Building,
}

pub(super) struct SearchBox {
	query: String,
	candidates: Vec<Candidate>,
	/// 符合输入的候选图标，最符合的在前。
	matched: Vec<usize>,
	files: Vec<Found>,
	state: Files,
	/// 搜文件时还有没给出来的。
	truncated: bool,
	/// 文件来自用户自己装的 Everything。
	external: bool,
	/// 它现在用不了，只搜了桌面图标。
	lost: bool,
	/// 桌面和文件两组各自展开了没有。
	opened: [bool; 2],
	/// Tab 换组时回到原来选中的。
	last: [Option<String>; 2],
	lines: Vec<Line>,
	chosen: Option<usize>,
	/// 没列出来的图标有几个。
	more: usize,
	/// 结果最高多少，DIP。
	room: f32,
}

impl SearchBox {
	pub(super) fn new(candidates: Vec<Candidate>, room: f32) -> Self {
		let mut new = Self {
			query: String::new(),
			candidates,
			matched: Vec::new(),
			files: Vec::new(),
			state: Files::Off,
			truncated: false,
			external: false,
			lost: false,
			opened: [false; 2],
			last: [None, None],
			lines: Vec::new(),
			chosen: None,
			more: 0,
			room,
		};
		new.arrange(false);
		new
	}

	/// 去掉两头空格的输入。
	pub(super) fn text(&self) -> &str {
		self.query.trim()
	}

	/// 桌面上已经列出来的，搜文件时不再重复。系统图标没有路径。
	pub(super) fn listed(&self) -> Vec<String> {
		self.matched.iter().map(|&i| &self.candidates[i].subject).filter(|s| !s.file.is_empty()).map(|s| s.key.clone()).collect()
	}

	/// 候选图标换了，输入和选中的不变。
	pub(super) fn replace(&mut self, candidates: Vec<Candidate>) {
		let chosen = self.chosen_key();
		self.candidates = candidates;
		self.forget();
		self.arrange(true);
		self.choose_key(chosen.as_ref());
	}

	/// 能不能搜文件，或者正在搜。
	pub(super) fn set_state(&mut self, state: Files) {
		if self.state != state {
			if state == Files::Waiting {
				self.keep_open();
			}
			self.state = state;
			self.arrange(true);
		}
	}

	/// 正看着靠后的几个，文件来了也不收起来。
	fn keep_open(&mut self) {
		self.opened[0] |= self.chosen.is_some_and(|c| c >= 4);
	}

	/// 文件来自哪一份 Everything。
	/// 用户自己装的那一份用不了，下面写着只搜了桌面。
	pub(super) const fn lost(&self) -> bool {
		self.lost
	}

	pub(super) fn set_external(&mut self, external: bool) {
		self.external = external;
	}

	/// 文件搜到了。`served` 是真的问过，不是用不了。`lost` 是用户自己装的那一份用不了。
	pub(super) fn arrive(&mut self, files: Vec<Found>, truncated: bool, served: bool, lost: bool) {
		if self.state == Files::Building {
			self.keep_open();
		}
		let before = self.chosen_key();
		self.lost = lost;
		self.truncated = truncated && !files.is_empty();
		(self.files, self.state) = (files, if served { Files::Ready } else { Files::Off });
		self.lay(before, true, true);
	}

	pub(super) fn finds(&self, path: &str) -> bool {
		self.files.iter().any(|f| f.path == path)
	}

	/// 上一次输入的结果都不要了。
	fn forget(&mut self) {
		// 各行按序号指着这些结果，要一起去掉。
		self.lines.clear();
		(self.matched, self.files, self.truncated, self.lost, self.opened, self.last) = (Vec::new(), Vec::new(), false, false, [false; 2], [None, None]);
		if self.state == Files::Waiting {
			self.state = Files::Ready;
		}
	}

	fn typed(&mut self, query: String) {
		self.query = query;
		self.forget();
		self.arrange(false);
		tell(Told::Typed);
	}

	fn key_of(&self, line: &Line) -> Option<(Group, &str)> {
		match line {
			Line::Head(..) => None,
			Line::Icon(group, i) => Some((*group, &self.candidates[*i].subject.key)),
			Line::File(i) => Some((Group::Files, &self.files[*i].path)),
		}
	}

	fn chosen_key(&self) -> Option<(Group, String)> {
		self.key_of(self.lines.get(self.chosen?)?).map(|(group, key)| (group, key.to_owned()))
	}

	/// 选中原来的那一个。同一个图标可能在常用和全部里各有一行，先找同一组的。
	fn choose_key(&mut self, wanted: Option<&(Group, String)>) {
		self.chosen = wanted.and_then(|(group, key)| {
			let find = |any: bool| self.lines.iter().position(|l| self.key_of(l).is_some_and(|(g, k)| k == key && (any && (g == Group::Files) == (*group == Group::Files) || g == *group)));
			find(false).or_else(|| find(true))
		});
	}

	/// 结果没有变，重新排一遍各行。`keep` 是留着原来选中的。
	fn arrange(&mut self, keep: bool) {
		self.lay(self.chosen_key(), keep, false);
	}

	/// 重新排一遍各行。`before` 是原来选中的，`keep` 是输入没有变，留着它。`arriving` 是文件刚搜到。
	fn lay(&mut self, before: Option<(Group, String)>, keep: bool, arriving: bool) {
		self.more = 0;
		let mut lines = Vec::new();
		if self.text().is_empty() {
			let shown: Vec<usize> = (0..self.candidates.len()).filter(|&i| !self.candidates[i].locked).collect();
			let score = |i: &usize| self.candidates[*i].subject.score;
			let mut frequent: Vec<usize> = shown.iter().copied().filter(|i| score(i) > 0.0).collect();
			frequent.sort_by(|a, b| score(b).total_cmp(&score(a)));
			frequent.truncate(FREQUENT);
			if !frequent.is_empty() {
				lines.push(Line::Head(Group::Frequent, 0));
				lines.extend(frequent.iter().map(|&i| Line::Icon(Group::Frequent, i)));
			}
			if !shown.is_empty() {
				let count = shown.len().min(BROWSE - frequent.len());
				lines.push(Line::Head(Group::All, 0));
				lines.extend(shown[..count].iter().map(|&i| Line::Icon(Group::All, i)));
				self.more = shown.len() - count;
			}
		} else {
			if self.matched.is_empty() {
				let subjects: Vec<Subject> = self.candidates.iter().map(|c| c.subject.clone()).collect();
				self.matched = desktop(&subjects, self.text());
			}
			let (found, files) = (self.matched.len(), self.files.len());
			let (first, second) = split(found, if self.state == Files::Waiting { 4 } else { files });
			if files > 0 && first > 0 {
				lines.push(Line::Head(Group::Desktop, found - first));
			}
			lines.extend(self.matched[..if self.opened[0] { found } else { first }].iter().map(|&i| Line::Icon(Group::Desktop, i)));
			if files > 0 {
				lines.push(Line::Head(Group::Files, files - second));
				lines.extend((0..if self.opened[1] { files } else { second }).map(Line::File));
			}
		}
		self.lines = lines;
		if !keep || arriving && before.is_none() && self.matched.is_empty() {
			self.chosen = self.lines.iter().position(|l| !matches!(l, Line::Head(..)));
		} else {
			self.choose_key(before.as_ref());
		}
	}

	/// 上下键走一行，跳过标题，到头以后从另一头接着走。
	fn step(&mut self, back: bool) {
		let count = self.lines.len();
		let start = self.chosen.unwrap_or(if back { 0 } else { count.wrapping_sub(1) });
		let next = (1..=count).map(|i| if back { (start + count - i) % count } else { (start + i) % count }).find(|&i| !matches!(self.lines[i], Line::Head(..)));
		if let Some(next) = next {
			self.choose(next);
		}
	}

	fn choose(&mut self, line: usize) {
		self.chosen = Some(line);
		reveal(self.label(line));
	}

	/// 在桌面和文件两组之间换，回到那一组原来选中的。
	fn swap(&mut self) {
		if self.matched.is_empty() || self.files.is_empty() {
			return;
		}
		let now = self.chosen_key();
		let from = usize::from(now.as_ref().is_some_and(|n| n.0 == Group::Files));
		self.last[from] = now.map(|n| n.1);
		let wanted = |l: &Line| self.key_of(l).filter(|(g, _)| (*g == Group::Files) == (from == 0));
		let same = self.lines.iter().position(|l| wanted(l).is_some_and(|(_, key)| self.last[1 - from].as_deref() == Some(key)));
		if let Some(to) = same.or_else(|| self.lines.iter().position(|l| wanted(l).is_some())) {
			self.choose(to);
		}
	}

	/// 展开或者收起一组。
	fn unfold(&mut self, group: Group) {
		let which = usize::from(group == Group::Files);
		self.opened[which] = !self.opened[which];
		self.arrange(true);
		if self.chosen.is_none() {
			self.chosen = self.lines.iter().position(|l| self.key_of(l).is_some_and(|(g, _)| (g == Group::Files) == (group == Group::Files)));
		}
		focus_on(QUERY);
	}

	fn open(&mut self, line: usize, locate: bool) {
		match self.lines.get(line) {
			Some(Line::Icon(_, i)) if !locate => tell(Told::Open(self.candidates[*i].subject.key.clone())),
			Some(Line::File(i)) => tell(Told::File { path: self.files[*i].path.clone(), locate }),
			_ => {}
		}
	}

	/// 一行叫什么，给屏幕阅读器和自动检查用。同一个图标在两组里的名字不同。
	fn label(&self, line: usize) -> String {
		match &self.lines[line] {
			Line::Head(group, _) => title(*group).to_owned(),
			Line::Icon(group, i) => {
				let c = &self.candidates[*i];
				if *group == Group::Frequent { format!("{} · {} · {}", c.subject.name, c.place, title(*group)) } else { format!("{} · {}", c.subject.name, c.place) }
			}
			Line::File(i) => self.files[*i].path.clone(),
		}
	}

	/// 检查用：各行的名字，标题前面有个「#」。
	pub(super) fn rows(&self) -> Vec<String> {
		(0..self.lines.len()).map(|i| format!("{}{}", if matches!(self.lines[i], Line::Head(..)) { "#" } else { "" }, self.label(i))).collect()
	}

	pub(super) fn chosen_row(&self) -> Option<String> {
		self.chosen.map(|c| self.label(c))
	}

	/// 一行结果都没有时说什么。
	pub(super) fn says(&self) -> &'static str {
		match self.state {
			Files::Off => text::search_no_result(),
			Files::Ready => t::search_no_matches(),
			Files::Waiting => t::searching_files(),
			Files::Building => t::building_file_index(),
		}
	}

	pub(super) fn state(&self) -> Files {
		self.state
	}

	fn head(&self, group: Group, more: usize) -> Node<Self> {
		let faint = |what: &str| words(what).size(12.0).tone(Tone::Secondary).unwrapped();
		let which = usize::from(group == Group::Files);
		let label = if self.opened[which] { t::search_collapse().to_owned() } else { t::search_expand(more) };
		let unfold = press(words(label).size(12.0).unwrapped(), move |b: &mut Self| b.unfold(group)).padding(8.0, 2.0, 8.0, 2.0).margin(12.0, 0.0, 0.0, 0.0).back(Back::Subtle).aside();
		row(vec![faint(title(group)).bold(), space(0.0, 0.0).fill(), faint(if self.external { t::external_search() } else { t::built_in_search() }).when(group == Group::Files), unfold.when(more > 0)]).margin(6.0, 1.0, 6.0, 1.0).padding(12.0, 8.0, 12.0, 2.0)
	}

	fn line(&self, at: usize) -> Node<Self> {
		// 选中的那一行和指着的一样，按设置露出来。
		let chosen = self.chosen == Some(at);
		let (mut titled, mut named) = (None, None);
		let (picture, name, stem, below, tail) = match &self.lines[at] {
			Line::Head(group, more) => return self.head(*group, *more),
			Line::Icon(_, i) => {
				let c = &self.candidates[*i];
				let mask = c.mask.item(chosen, false);
				titled = c.mask.blurred_title(chosen).map(|level| (level, mask.reveal));
				named = mask.blurred_name().map(|level| (level, mask.reveal));
				let picture = match &c.icon {
					Some((sheet, from)) if mask.icons => {
						let (sheet, from, tint) = (sheet.clone(), *from, c.tint);
						sketch(32.0, 32.0, Rc::new(move |c: &ui::Canvas, area| if mask.reveal && c.hovered() { c.tile(&sheet, &from, area) } else { c.blob(tint, area) }))
					}
					Some((sheet, from)) => {
						let (sheet, from) = (sheet.clone(), *from);
						sketch(32.0, 32.0, Rc::new(move |c: &ui::Canvas, area| c.tile(&sheet, &from, area)))
					}
					// 图标还没取到，先放一个空白文件。
					None => symbol('\u{E7C3}'),
				};
				(picture, c.subject.name.clone(), c.subject.stem().to_owned(), c.place.clone(), None)
			}
			Line::File(i) => {
				let path = Path::new(&self.files[*i].path);
				let part = |p: Option<&std::ffi::OsStr>| p.map_or(String::new(), |p| p.to_string_lossy().into_owned());
				let folder = path.parent().map_or(String::new(), |p| short_folder(&p.to_string_lossy()));
				let locate = press(glyph('\u{E838}', 16.0), move |b: &mut Self| b.open(at, true)).padding(9.0, 6.0, 9.0, 6.0).back(Back::Subtle).aside().tip(t::search_locate()).named(format!("{}：{}", t::search_locate(), self.label(at)));
				(symbol('\u{E8A5}'), part(path.file_name()), part(path.file_stem()), folder, Some(locate))
			}
		};
		let mut caption = Words { wrap: false, trim: true, ..Words::new(&*name, 14.0) };
		caption.spans = marks(&name, &stem, self.text()).into_iter().map(|(start, end)| Span { start, end, tone: Some(Tone::Fixed(hit())), bold: true, ..Default::default() }).collect();
		caption.blurred = named;
		let caption = Node { kind: Kind::Text(caption, Vec::new()), ..ui::nothing() };
		let below = Words { tone: Tone::Secondary, trim: true, blurred: titled, ..Words::new(below, 12.0) };
		let below = Node { kind: Kind::Text(below, Vec::new()), ..ui::nothing() }.margin(0.0, 1.0, 0.0, 0.0);
		let mut parts = vec![picture, column(vec![caption, below]).fill().margin(12.0, 0.0, if tail.is_some() { 10.0 } else { 0.0 }, 0.0)];
		parts.extend(tail);
		let mut hash = DefaultHasher::new();
		self.key_of(&self.lines[at]).hash(&mut hash);
		let open = move |b: &mut Self| {
			b.chosen = Some(at);
			b.open(at, false);
		};
		press(row(parts), open).margin(6.0, 1.0, 6.0, 1.0).padding(12.0, 6.0, 12.0, 6.0).back(Back::Row(chosen)).corner(6.0).aside().keyed(hash.finish()).named(self.label(at))
	}
}

fn title(group: Group) -> &'static str {
	match group {
		Group::Frequent => text::search_frequent(),
		Group::All => text::search_all(),
		Group::Desktop => t::search_desktop_group(),
		Group::Files => t::search_files_group(),
	}
}

fn symbol<T>(which: char) -> Node<T> {
	ui::stack(vec![glyph(which, 23.0).tone(Tone::Secondary).at(Align::Center)]).fixed(32.0).tall(32.0)
}

/// 命中的首字母的颜色。
fn hit() -> [f32; 4] {
	argb(if Palette::read().dark { 0xFFFF_BA70 } else { 0xFF9B_4000 })
}

/// 名称里要着色的首字母，位置按 UTF-16 算。
fn marks(name: &str, stem: &str, text: &str) -> Vec<(u32, u32)> {
	let units = |at: usize| name[..at].encode_utf16().count() as u32;
	highlights(name, stem, text).into_iter().map(|at| (units(at), units(at) + 1)).collect()
}

impl ui::window::App for SearchBox {
	fn view(&self) -> Node<Self> {
		let hint = if self.state == Files::Off { text::search_placeholder() } else { t::file_search_placeholder() };
		let input = field(ui::Field { text: self.query.clone(), hint: hint.to_owned(), lines: 1, bare: true, ..Default::default() }, Self::typed).named(QUERY).fill().margin(14.0, 0.0, 0.0, 0.0);
		let top = row(vec![glyph('\u{E721}', 18.0).tone(Tone::Secondary), input]).tall(56.0).padding(18.0, 0.0, 18.0, 0.0);
		let empty = self.lines.is_empty();
		// 建索引要等一阵子，桌面图标先全列着，下面说一声。
		let building = self.state == Files::Building && !empty && !self.text().is_empty();
		let list = scroll(column((0..self.lines.len()).map(|i| self.line(i)).collect())).at_most(f32::INFINITY, self.room);
		let note = if self.lost {
			t::external_search_fallback().to_owned()
		} else if building {
			t::building_file_index().to_owned()
		} else if self.truncated {
			t::refine_file_search().to_owned()
		} else {
			text::search_more(self.more)
		};
		let results = column(vec![
			list.when(!empty),
			words(self.says()).size(14.0).tone(Tone::Secondary).margin(18.0, 8.0, 18.0, 8.0).when(empty),
			words(note).size(12.0).tone(Tone::Secondary).margin(18.0, 6.0, 18.0, 4.0).when(self.lost || building || self.truncated || self.more > 0),
		]);
		// 桌面上一个图标都没有，又没输入时，只剩输入框。
		let below = column(vec![ui::line(), results.margin(0.0, 5.0, 0.0, 6.0)]).when(!empty || !self.text().is_empty());
		column(vec![top, below]).back(Back::Floating).corner(10.0).margin(EDGE, EDGE, EDGE, EDGE)
	}

	fn title(&self) -> String {
		text::search_title().to_owned()
	}

	fn palette(&self) -> Palette {
		let mut p = Palette::read();
		if !p.contrast {
			(p.text, p.faint) = if p.dark { (argb(0xFFFF_FFFF), argb(0x99FF_FFFF)) } else { (argb(0xFF1B_1B1B), argb(0x8A00_0000)) };
			(p.popup, p.popup_edge) = if p.dark { (argb(0xFA2B_2B2B), argb(0x33FF_FFFF)) } else { (argb(0xFAF9_F9F9), argb(0x1F00_0000)) };
			p.divider = p.popup_edge;
		}
		p
	}

	fn intercept(&mut self, stroke: Stroke) -> bool {
		tell(Told::Used);
		match VIRTUAL_KEY(stroke.code) {
			VK_ESCAPE => tell(Told::Closed),
			VK_DOWN | VK_UP => self.step(stroke.is(VK_UP)),
			VK_TAB => self.swap(),
			VK_RETURN => {
				if let Some(chosen) = self.chosen {
					self.open(chosen, stroke.control);
				}
			}
			_ => return false,
		}
		true
	}

	fn hovered(&mut self) {
		tell(Told::Used);
	}

	fn deactivated(&mut self) {
		tell(Told::Left);
	}
}

/// 按图标的路径去掉重复的，先出现的留下。
pub(super) fn distinct(candidates: Vec<Candidate>) -> Vec<Candidate> {
	let mut seen = HashSet::new();
	candidates.into_iter().filter(|c| seen.insert(text::fold(&c.subject.key))).collect()
}

#[cfg(test)]
mod tests {
	use super::*;

	fn candidate(name: &str, score: f64, locked: bool) -> Candidate {
		let subject = Subject { name: name.trim_end_matches(".lnk").to_owned(), file: name.to_owned(), key: format!(r"C:\桌面\{name}"), folder: false, score };
		Candidate { subject, place: "桌面".to_owned(), locked, icon: None, mask: Mask::default(), tint: [0.0; 3] }
	}

	fn many(count: usize) -> Vec<Candidate> {
		(1..=count).map(|i| candidate(&format!("文件 {i:02}.txt"), 0.0, false)).collect()
	}

	fn file(name: &str) -> Found {
		Found { path: format!(r"D:\资料\{name}"), modified: None }
	}

	#[test]
	fn frequent_ones_come_first_before_typing() {
		let mut list = many(12);
		for (i, score) in [(3, 1.0), (7, 5.0), (1, 2.0), (0, 0.5), (9, 3.0)] {
			list[i].subject.score = score;
		}
		list.push(candidate("锁着的.txt", 9.0, true));
		let b = SearchBox::new(list, 500.0);
		let rows = b.rows();
		assert_eq!(rows[..5], ["#常用", "文件 08.txt · 桌面 · 常用", "文件 10.txt · 桌面 · 常用", "文件 02.txt · 桌面 · 常用", "文件 04.txt · 桌面 · 常用"]);
		assert_eq!((rows[5].as_str(), rows.len(), b.more), ("#全部", 12, 6));
		assert!(!rows.iter().any(|r| r.contains("锁着的")));
		assert_eq!(b.chosen, Some(1));
	}

	#[test]
	fn arrows_wrap_and_skip_headers() {
		let mut b = SearchBox::new(many(2), 500.0);
		assert_eq!(b.rows(), ["#全部", "文件 01.txt · 桌面", "文件 02.txt · 桌面"]);
		b.step(false);
		assert_eq!(b.chosen, Some(2));
		b.step(false);
		assert_eq!(b.chosen, Some(1));
		b.step(true);
		assert_eq!(b.chosen, Some(2));
		let mut empty = SearchBox::new(Vec::new(), 500.0);
		empty.step(false);
		empty.step(true);
		assert_eq!((empty.chosen, empty.lines.len()), (None, 0));
	}

	#[test]
	fn typing_finds_locked_ones_too() {
		let mut b = SearchBox::new(vec![candidate("报告.txt", 0.0, false), candidate("锁着的报告.txt", 0.0, true)], 500.0);
		b.typed("报告".to_owned());
		assert_eq!(b.rows(), ["报告.txt · 桌面", "锁着的报告.txt · 桌面"]);
		b.typed("没有".to_owned());
		assert_eq!((b.rows().len(), b.chosen), (0, None));
	}

	#[test]
	fn files_arrive_without_moving_the_choice() {
		let mut b = SearchBox::new(many(8), 500.0);
		b.set_state(Files::Ready);
		b.typed("文件".to_owned());
		assert_eq!(b.rows().len(), 8);
		b.step(false);
		let chosen = b.chosen_row();
		b.set_state(Files::Waiting);
		assert_eq!((b.rows().len(), b.chosen_row()), (4, chosen.clone()));
		b.arrive((0..6).map(|i| file(&format!("文件{i}.txt"))).collect(), true, true, false);
		assert_eq!((b.rows().len(), b.chosen_row(), b.truncated), (10, chosen, true));
		b.unfold(Group::Files);
		assert_eq!(b.rows().len(), 12);
		// Tab 在两组之间来回，回到原来的位置。
		b.swap();
		assert_eq!(b.chosen_row().unwrap(), r"D:\资料\文件0.txt");
		b.step(false);
		b.swap();
		assert_eq!(b.chosen_row().unwrap(), "文件 02.txt · 桌面");
		b.swap();
		assert_eq!(b.chosen_row().unwrap(), r"D:\资料\文件1.txt");
	}

	#[test]
	fn the_first_file_is_chosen_only_when_nothing_else_matched() {
		let mut b = SearchBox::new(many(3), 500.0);
		b.set_state(Files::Ready);
		b.typed("别处".to_owned());
		b.set_state(Files::Waiting);
		assert_eq!(b.chosen, None);
		b.arrive(vec![file("别处.txt")], false, true, false);
		assert_eq!(b.rows(), ["#文件", r"D:\资料\别处.txt"]);
		assert_eq!(b.chosen, Some(1));
	}

	/// 建索引要一阵子，这时桌面图标全列着。正看着靠后的，文件来了也不收起来。
	#[test]
	fn icons_stay_while_the_index_is_built() {
		let mut b = SearchBox::new(many(8), 500.0);
		b.set_state(Files::Ready);
		b.typed("文件".to_owned());
		b.set_state(Files::Waiting);
		assert_eq!((b.rows().len(), b.says()), (4, t::searching_files()));
		b.set_state(Files::Building);
		assert_eq!((b.rows().len(), b.says()), (8, t::building_file_index()));
		(0..5).for_each(|_| b.step(false));
		let chosen = b.chosen_row();
		b.arrive(vec![file("文件甲.txt")], false, true, false);
		assert_eq!((b.rows().len(), b.chosen_row(), b.says()), (11, chosen, t::search_no_matches()));
		// 接着输入时还在建。
		b.set_state(Files::Building);
		b.typed("没有".to_owned());
		assert_eq!((b.rows().len(), b.says()), (0, t::building_file_index()));
	}

	/// 列着文件时接着输入、结果又来一次，或者搜不了了。
	#[test]
	fn listed_files_can_be_replaced_at_any_time() {
		let mut b = SearchBox::new(many(1), 500.0);
		b.set_state(Files::Ready);
		b.typed("别处".to_owned());
		b.arrive(vec![file("别处 1.txt"), file("别处 2.txt")], false, true, false);
		b.step(false);
		b.arrive(vec![file("别处 2.txt"), file("别处 3.txt"), file("别处 1.txt")], false, true, false);
		assert_eq!(b.chosen_row().unwrap(), r"D:\资料\别处 2.txt");
		b.typed("别处 3".to_owned());
		assert_eq!((b.rows().len(), b.chosen), (0, None));
		b.arrive(vec![file("别处 3.txt")], false, true, false);
		b.arrive(Vec::new(), false, false, false);
		assert_eq!((b.rows().len(), b.chosen), (0, None));
	}

	#[test]
	fn marks_count_in_utf16() {
		assert_eq!(marks("😀 Visual Studio", "😀 Visual Studio", "vs"), [(3, 4), (10, 11)]);
	}
}
