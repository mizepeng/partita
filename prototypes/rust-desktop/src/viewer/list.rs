//! 文件夹和压缩包的清单：排序、展开收起、选中，进子文件夹。规则与 WPF 版 `Views/FilePreviewWindow.Entries.cs` 一致。

use windows::core::Result;

use super::look::{Ink, Look};
use super::pane::Pane;
use crate::files::compare_names;
use crate::preview::{Entry, Kind, extension};
use crate::ui::layout::Measure as _;
use crate::ui::Canvas;
use crate::ui::theme::Tone;
use crate::ui::{Area, Face, Line, Phase, Touch, Words};

/// 四周的空。
const EDGE: f32 = 8.0;
/// 行和行之间、行的右边留多少。
const GAP: (f32, f32) = (12.0, 1.0);

#[derive(Clone, Debug, PartialEq)]
pub struct Row {
	pub name: String,
	/// 在压缩包里的完整位置。
	pub path: String,
	depth: usize,
	pub folder: bool,
	size: Option<u64>,
	children: Vec<Row>,
	expanded: bool,
}

/// 只用清单里的名称搭目录，不当成本机的路径。压缩包可能没有列文件夹，也可能先列文件再列文件夹。
fn tree(entries: Vec<Entry>, archive: bool) -> Vec<Row> {
	let mut root: Vec<Row> = Vec::new();
	for entry in entries {
		let mut parts: Vec<String> = Vec::new();
		if archive {
			// 最多九层，更深的留在最后一段里。
			let mut rest = entry.name.trim_start_matches(['/', '\\']);
			while !rest.is_empty() {
				let end = if parts.len() == 8 { rest.len() } else { rest.find(['/', '\\']).unwrap_or(rest.len()) };
				parts.push(rest[..end].to_owned());
				rest = rest[end..].trim_start_matches(['/', '\\']);
			}
		} else {
			parts.push(entry.name.clone());
		}
		let mut parent = &mut root;
		let count = parts.len();
		for (i, name) in parts.iter().enumerate() {
			if i + 1 == count && !entry.folder {
				parent.push(Row { name: name.clone(), path: entry.name.clone(), depth: i, folder: false, size: entry.size, children: Vec::new(), expanded: true });
				break;
			}
			let at = parent.iter().position(|r| r.folder && r.name == *name).unwrap_or_else(|| {
				parent.push(Row { name: name.clone(), path: parts[..=i].join("/"), depth: i, folder: true, size: None, children: Vec::new(), expanded: true });
				parent.len() - 1
			});
			parent = &mut parent[at].children;
		}
	}
	root
}

fn has_sizes(rows: &[Row]) -> bool {
	rows.iter().any(|r| !r.folder && r.size.is_some() || has_sizes(&r.children))
}

fn sort(rows: &mut [Row], by_size: bool, descending: bool) {
	let turn = |order: std::cmp::Ordering, on: bool| if on { order.reverse() } else { order };
	rows.sort_by(|a, b| {
		let size = if by_size { turn(a.size.cmp(&b.size), descending) } else { std::cmp::Ordering::Equal };
		b.folder.cmp(&a.folder).then(size).then_with(|| turn(compare_names(&a.name, &b.name), !by_size && descending))
	});
	rows.iter_mut().for_each(|r| sort(&mut r.children, by_size, descending));
}

/// 每一行从根起依次是第几个。
fn flatten(rows: &[Row], above: &[usize], out: &mut Vec<Vec<usize>>) {
	for (i, row) in rows.iter().enumerate() {
		let here = [above, &[i]].concat();
		out.push(here.clone());
		if row.expanded {
			flatten(&row.children, &here, out);
		}
	}
}

fn icon(row: &Row) -> char {
	let kind = if row.folder {
		Kind::Folder
	} else {
		match &*extension(&row.name) {
			"jpg" | "jpeg" | "png" | "bmp" | "gif" | "webp" | "svg" => Kind::Image,
			"pdf" => Kind::Pdf,
			"zip" | "7z" | "rar" | "tar" => Kind::Archive,
			"pptx" | "odp" => Kind::Slides,
			"csv" | "tsv" | "xlsx" | "ods" => Kind::Spreadsheet,
			"mp3" | "wav" | "flac" => Kind::Audio,
			"mkv" | "mp4" | "mov" => Kind::Video,
			_ => Kind::Document,
		}
	};
	super::symbol(kind)
}

impl Row {
	/// 能展开收起。
	pub fn opens(&self) -> bool {
		!self.children.is_empty()
	}
}

/// 点了一行以后要做什么。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pick {
	None,
	/// 双击，或者按了回车。
	Enter,
}

#[derive(Clone)]
pub struct List {
	rows: Vec<Row>,
	shown: Vec<Vec<usize>>,
	pub pane: Pane,
	pub by_size: bool,
	pub descending: bool,
	pub chosen: Option<usize>,
	over: Option<usize>,
	/// 按下的时候这一行就已经选中，松开时展开或者收起。
	toggles: bool,
	archive: bool,
	font: f32,
	corner: f32,
	row: f32,
	ink: Ink,
}

impl List {
	pub fn new(entries: Vec<Entry>, archive: bool, look: &Look, ink: &Ink) -> Self {
		let mut made = Self {
			rows: tree(entries, archive),
			shown: Vec::new(),
			pane: Pane::default(),
			by_size: false,
			descending: false,
			chosen: None,
			over: None,
			toggles: false,
			archive,
			font: look.font(),
			corner: look.button(),
			row: 0.0,
			ink: *ink,
		};
		made.sort();
		made
	}

	/// 换了外观。
	pub fn dress(&mut self, look: &Look, ink: &Ink) {
		(self.font, self.corner, self.ink) = (look.font(), look.button(), *ink);
	}

	pub fn count(&self) -> usize {
		self.shown.len()
	}

	pub fn has_sizes(&self) -> bool {
		has_sizes(&self.rows)
	}

	fn sort(&mut self) {
		sort(&mut self.rows, self.by_size, self.descending);
		self.refresh();
	}

	fn refresh(&mut self) {
		self.shown.clear();
		flatten(&self.rows, &[], &mut self.shown);
	}

	/// 点了按名称或者按大小：再点一次反过来，换过去时大小从大到小。
	pub fn order(&mut self, by_size: bool) {
		self.descending = if by_size == self.by_size { !self.descending } else { by_size };
		self.by_size = by_size;
		self.chosen = None;
		self.sort();
		self.pane.y.to(0.0);
	}

	/// 接着用上一层的排序。没有大小可比时改回按名称。
	pub fn keep_order(&mut self, by_size: bool, descending: bool) {
		if !by_size || self.has_sizes() {
			(self.by_size, self.descending) = (by_size, descending);
			self.sort();
		}
	}

	pub fn get(&self, at: usize) -> Option<&Row> {
		let mut path = self.shown.get(at)?.iter();
		let mut row = self.rows.get(*path.next()?)?;
		for &i in path {
			row = row.children.get(i)?;
		}
		Some(row)
	}

	pub fn picked(&self) -> Option<&Row> {
		self.get(self.chosen?)
	}

	/// 展开或者收起选中的一行。
	pub fn toggle(&mut self) {
		let Some(path) = self.chosen.and_then(|at| self.shown.get(at)).cloned() else {
			return;
		};
		let mut rows = &mut self.rows;
		for (level, &i) in path.iter().enumerate() {
			if level + 1 == path.len() {
				rows[i].expanded = !rows[i].expanded || rows[i].children.is_empty();
				break;
			}
			rows = &mut rows[i].children;
		}
		self.refresh();
		self.reveal();
	}

	pub fn reveal(&mut self) {
		if let Some(at) = self.chosen {
			let top = EDGE + at as f32 * self.row;
			self.pane.y.show(top, top + self.row);
		}
	}

	/// 上下移动选中的一行。
	pub fn step(&mut self, by: isize) {
		let last = self.shown.len().saturating_sub(1);
		let to = self.chosen.map_or(-1, |c| c as isize).saturating_add(by).clamp(0, last as isize);
		self.chosen = Some(to as usize);
		self.reveal();
	}

	pub fn draw(&mut self, canvas: &Canvas, area: Area) -> Result<()> {
		let name = |text: &str| Words { wrap: false, trim: true, tone: Tone::Fixed(self.ink.body), ..Words::new(text, self.font) };
		let symbol = |c: char, size: f32| Words { face: Face::Symbol, wrap: false, ..Words::new(c, size) };
		self.row = (canvas.text(&name("Ag国"), f32::INFINITY).1.max(16.0) + 16.0 + 2.0 * GAP.1).ceil();
		self.pane.fit((area.width, area.height), (0.0, 2.0 * EDGE + self.shown.len() as f32 * self.row));
		let first = ((self.pane.y.at - EDGE) / self.row).max(0.0) as usize;
		for at in first..self.shown.len() {
			let top = area.y + EDGE + at as f32 * self.row - self.pane.y.at;
			if top > area.bottom() {
				break;
			}
			let row = self.get(at).expect("编号都在范围里");
			let whole = Area::new(area.x + EDGE, top + GAP.1, (self.pane.x.view - 2.0 * EDGE - GAP.0).max(40.0), self.row - 2.0 * GAP.1);
			if self.chosen == Some(at) {
				canvas.fill(whole, self.corner, self.ink.selection);
			} else if self.over == Some(at) {
				canvas.fill(whole, self.corner, self.ink.hover);
			}
			let mut inner = whole.shrink([12.0 + row.depth.min(8) as f32 * 20.0, 0.0, 12.0, 0.0]);
			let mut take = |width: f32| {
				let part = Area { width, ..inner };
				inner = inner.shrink([width, 0.0, 0.0, 0.0]);
				part
			};
			let arrow = take(20.0);
			if !row.children.is_empty() {
				canvas.line(&symbol(if row.expanded { '\u{E70D}' } else { '\u{E76C}' }, 11.0), arrow, self.ink.body)?;
			}
			canvas.line(&symbol(icon(row), 16.0), take(28.0), self.ink.accent)?;
			let detail = Self::detail(row);
			if !detail.is_empty() {
				let detail = name(&detail);
				let width = canvas.text(&detail, f32::INFINITY).0.ceil();
				canvas.line(&detail, Area { x: inner.right() - width, width, ..inner }, self.ink.quiet)?;
				inner.width -= width + 16.0;
			}
			canvas.line(&name(&row.name), inner, self.ink.body)?;
		}
		self.pane.draw(canvas, area, &self.ink)
	}

	/// 右边写的，文件夹写「文件夹」，文件写多大。
	fn detail(row: &Row) -> String {
		if row.folder { crate::text::settings::file_preview_folder().to_owned() } else { row.size.map(crate::text::file_size).unwrap_or_default() }
	}

	/// 给屏幕阅读器的各行。`area` 是这一块在窗口里的哪里。
	pub fn lines(&self, area: Area) -> Vec<Line> {
		let row = |at: usize| {
			let row = self.get(at)?;
			let top = area.y + EDGE + at as f32 * self.row - self.pane.y.at;
			let place = Area::new(area.x + EDGE, top + GAP.1, (self.pane.x.view - 2.0 * EDGE - GAP.0).max(40.0), self.row - 2.0 * GAP.1);
			let help = if row.path == row.name { Self::detail(row) } else { row.path.clone() };
			Some(Line { name: row.name.clone(), help, area: place, chosen: self.chosen == Some(at) })
		};
		(0..self.count()).filter_map(row).collect()
	}

	/// 选中第几行，滚到看得见。
	pub fn pick(&mut self, at: usize) {
		self.chosen = Some(at.min(self.count().saturating_sub(1)));
		self.reveal();
	}

	fn row_at(&self, touch: &Touch) -> Option<usize> {
		let at = (touch.y + self.pane.y.at - EDGE) / self.row.max(1.0);
		(at >= 0.0 && touch.x >= EDGE && touch.x < self.pane.x.view - EDGE - GAP.0).then_some(at as usize).filter(|&at| at < self.shown.len())
	}

	/// 鼠标停在哪一行，它在压缩包里的完整位置当提示。
	pub fn pointed(&self) -> Option<&Row> {
		self.get(self.over?)
	}

	pub fn touch(&mut self, touch: &Touch) -> Pick {
		if self.pane.touch(touch) {
			self.over = None;
			return Pick::None;
		}
		let at = self.row_at(touch);
		match touch.phase {
			Phase::Hover => self.over = at,
			Phase::Leave => self.over = None,
			Phase::Down => {
				self.toggles = at.is_some() && self.chosen == at;
				self.chosen = at.or(self.chosen);
				// 文件夹里双击就进去或者打开，压缩包里仍当成点了两下。
				if touch.clicks == 2 && at.is_some() && !self.archive {
					self.toggles = false;
					return Pick::Enter;
				}
			}
			Phase::Up if self.toggles && at == self.chosen => {
				self.toggles = false;
				self.toggle();
			}
			_ => {}
		}
		Pick::None
	}
}

#[cfg(test)]
mod tests {
	use super::*;
	use crate::ui::theme::Palette;

	fn entry(name: &str, size: Option<u64>) -> Entry {
		Entry { name: name.trim_end_matches('/').to_owned(), folder: name.ends_with('/'), size }
	}

	fn list(entries: Vec<Entry>, archive: bool) -> List {
		let look = Look { tint: [0.1; 3], opacity: 1.0, light: false, under: None, border: true, corner: 8.0, staff: false, family: None, size: 13.0 };
		List::new(entries, archive, &look, &Ink::new(&look, &Palette::plain(true, [[0; 3]; 7])))
	}

	fn names(list: &List) -> Vec<&str> {
		(0..list.count()).map(|i| &*list.get(i).unwrap().name).collect()
	}

	#[test]
	fn archives_become_folders() {
		let mut made = list(vec![entry("b/说明.txt", Some(5)), entry("a.txt", Some(9)), entry("b/", None), entry(r"b\c\深.txt", None)], true);
		assert_eq!(names(&made), ["b", "c", "深.txt", "说明.txt", "a.txt"]);
		assert_eq!(made.get(1).unwrap().path, "b/c");
		made.chosen = Some(0);
		made.toggle();
		assert_eq!(names(&made), ["b", "a.txt"]);
		made.toggle();
		assert_eq!(made.count(), 5);
		// 文件没有下一层，点了还是原样。
		made.chosen = Some(4);
		made.toggle();
		assert_eq!(made.count(), 5);
	}

	#[test]
	fn names_and_sizes_take_turns() {
		let mut made = list(vec![entry("文件 10.txt", Some(1)), entry("文件 2.txt", Some(3)), entry("目录/", None), entry("无.txt", None)], false);
		assert_eq!(names(&made)[..3], ["目录", "文件 2.txt", "文件 10.txt"]);
		made.order(true);
		assert_eq!((made.descending, &names(&made)[..3]), (true, &["目录", "文件 2.txt", "文件 10.txt"][..]));
		made.order(true);
		assert_eq!(names(&made), ["目录", "无.txt", "文件 10.txt", "文件 2.txt"]);
		made.order(false);
		assert!(!made.descending && !made.by_size);
	}

	#[test]
	fn paths_never_leave_the_archive() {
		let made = list(vec![entry("/../../x.txt", None), entry("a/b/c/d/e/f/g/h/i/j.txt", None)], true);
		assert_eq!(names(&made)[..2], ["..", ".."]);
		assert_eq!(names(&made).last().copied(), Some("i/j.txt"));
	}

	#[test]
	fn keys_stay_inside() {
		let mut made = list(vec![entry("1", None), entry("2", None), entry("3", None)], false);
		made.step(1);
		assert_eq!(made.chosen, Some(0));
		made.step(8);
		assert_eq!(made.chosen, Some(2));
		made.step(-100);
		assert_eq!(made.chosen, Some(0));
	}
}
