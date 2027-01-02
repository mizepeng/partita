//! 排版：算出每个控件的位置，把一棵 [`Node`] 摊平成从下到上的一列。只有计算，字有多宽由外面给。

use std::collections::HashMap;
use std::ops::Range;
use std::rc::Rc;

use windows::core::PCWSTR;

use super::{Align, Area, Back, Face, Field, Item, Kind, Mark, Node, Picture, Role, Sketch, Sort, Voice, Width, Words};

/// 量文字。
pub trait Measure {
	/// 最多这么宽时，实际多宽多高。
	fn text(&self, words: &Words, room: f32) -> (f32, f32);
	/// 其中一段占的几块地方，相对文字的左上角。
	fn ranges(&self, words: &Words, room: f32, range: &Range<u32>) -> Vec<Area>;
}

pub enum Shape {
	None,
	Back(Back),
	Text(Words),
	Mark(Mark),
	/// 收起的下拉框，选着的一项。
	Combo(Option<Item>),
	/// 滑块，和它的值。
	Slider(super::Range, f64),
	Edit(Box<Field>),
	Progress(Option<f32>),
	Picture(Rc<Picture>),
	Sketch(Sketch),
	/// 鼠标指着才有的下划线。
	Underline(super::Tone),
	/// 后面的几项是一个列表，不用画。
	List,
}

/// 放好的一块。
pub struct Placed<T> {
	/// 每次重新排版，同一个控件的编号不变。
	pub id: u64,
	/// 外面最近的一层能点的，自己能点就是自己，没有是 0。画的时候看它有没有被按着。
	pub owner: u64,
	pub area: Area,
	/// 只画、只响应这个范围以内。
	pub clip: Area,
	pub opacity: f32,
	pub enabled: bool,
	pub shape: Shape,
	pub corner: f32,
	pub role: Role<T>,
	pub sort: Sort,
	pub name: String,
	pub tip: Option<String>,
	/// 被对话框盖住了，只画，别的都不能做。
	pub covered: bool,
	/// 见 [`Node::live`]。
	pub live: bool,
	/// 见 [`Node::aside`]。
	pub aside: bool,
	/// 见 [`Node::pointer`]。
	pub pointer: Option<PCWSTR>,
	/// 见 [`Node::voice`]。
	pub voice: Option<Voice<T>>,
}

impl<T> Placed<T> {
	/// 能用键盘走到。
	pub fn focusable(&self) -> bool {
		self.enabled && !self.aside && !matches!(self.role, Role::None | Role::Touch(_))
	}

	pub fn visible(&self) -> Area {
		self.area.intersect(self.clip)
	}
}

/// 能滚动的一块。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Scrolled {
	pub id: u64,
	pub view: Area,
	/// 里面的内容多高。
	pub content: f32,
	pub offset: f32,
}

impl Scrolled {
	pub fn furthest(&self) -> f32 {
		(self.content - self.view.height).max(0.0)
	}
}

pub struct Layout<T> {
	pub items: Vec<Placed<T>>,
	pub scrolls: Vec<Scrolled>,
}

impl<T> Default for Layout<T> {
	fn default() -> Self {
		Self { items: Vec::new(), scrolls: Vec::new() }
	}
}

/// 从外层带进来的情况。
#[derive(Clone, Copy)]
struct Around {
	clip: Area,
	opacity: f32,
	enabled: bool,
	owner: u64,
}

struct Flow<'a, T> {
	measure: &'a dyn Measure,
	offsets: &'a HashMap<u64, f32>,
	out: Layout<T>,
	/// 刚放好的文字，后面没有名字的控件就叫这个。
	label: String,
}

/// 排满 `size` 这么大的一块。`offsets` 是各个滚动区滚到了哪里。
pub fn lay<T>(root: Node<T>, size: (f32, f32), measure: &dyn Measure, offsets: &HashMap<u64, f32>) -> Layout<T> {
	let mut flow = Flow { measure, offsets, out: Layout::default(), label: String::new() };
	let area = Area::new(0.0, 0.0, size.0, size.1);
	flow.place(root, area, 1, Around { clip: area, opacity: 1.0, enabled: true, owner: 0 });
	flow.out
}

/// 不管给多高时，`root` 在这个宽度里需要多大。
pub fn natural<T>(root: &Node<T>, room: f32, measure: &dyn Measure) -> (f32, f32) {
	size(root, room, measure)
}

/// 第几个孩子的编号。
fn child(parent: u64, key: Option<u64>, index: usize) -> u64 {
	let salt = key.map_or(index as u64 + 1, |k| k.wrapping_mul(0x9E37_79B9) | 1 << 63);
	// SplitMix64 的混合。混得不够的话，层数和序号不同的两块会撞成一个编号，滚一边另一边也跟着动。
	let mut mixed = parent.rotate_left(17).wrapping_add(salt.wrapping_mul(0x9E37_79B9_7F4A_7C15));
	mixed = (mixed ^ (mixed >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
	mixed = (mixed ^ (mixed >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
	(mixed ^ (mixed >> 31)) | 1
}

/// 连外边距一起多大。
fn size<T>(node: &Node<T>, room: f32, measure: &dyn Measure) -> (f32, f32) {
	if matches!(node.kind, Kind::Nothing) {
		return (0.0, 0.0);
	}
	let [left, top, right, bottom] = node.margin;
	let fixed = if let Width::Fixed(w) = node.width { Some(w) } else { None };
	let outer = fixed.unwrap_or((room - left - right).max(0.0)).min(node.most.0);
	let [l, t, r, b] = node.padding;
	let (width, height) = inner(node, (outer - l - r).max(0.0), measure);
	let width = fixed.unwrap_or(width + l + r).max(node.least.0).min(node.most.0);
	let height = node.height.unwrap_or(height + t + b).max(node.least.1).min(node.most.1);
	(width + left + right, height + top + bottom)
}

/// 里面的内容多大。
fn inner<T>(node: &Node<T>, room: f32, measure: &dyn Measure) -> (f32, f32) {
	match &node.kind {
		Kind::Nothing | Kind::Space => (0.0, 0.0),
		Kind::Column(children) => children.iter().map(|c| size(c, room, measure)).fold((0.0, 0.0), |(w, h), (cw, ch)| (f32::max(w, cw), h + ch)),
		Kind::Stack(children) => children.iter().map(|c| size(c, room, measure)).fold((0.0, 0.0), |(w, h), (cw, ch)| (f32::max(w, cw), f32::max(h, ch))),
		Kind::Row(children) => {
			let widths = shares(children, room, measure);
			children.iter().zip(widths).map(|(c, w)| size(c, w, measure)).fold((0.0, 0.0), |(w, h), (cw, ch)| (w + cw, f32::max(h, ch)))
		}
		Kind::Wrap(children, across, down) => wrapped(children, (*across, *down), room, measure).1,
		Kind::Scroll(content) | Kind::Cover(content) => size(content, room, measure),
		Kind::Text(words, _) => measure.text(words, room),
		Kind::Mark(_) => (20.0, 20.0),
		Kind::Combo => {
			let Role::Choose { items, .. } = &node.role else {
				return (0.0, 0.0);
			};
			let widest = items.iter().map(|i| measure.text(&Words { wrap: false, ..Words::new(&*i.text, 12.0) }, f32::INFINITY).0).fold(0.0, f32::max);
			(widest + 50.0, 32.0)
		}
		Kind::Slider | Kind::Edit(_) => (room, 32.0),
		Kind::Progress(_) => (room, 4.0),
		Kind::Picture(picture) if room.is_finite() => (room, room * picture.height as f32 / picture.width as f32),
		Kind::Picture(_) | Kind::Sketch(_) => (0.0, 0.0),
	}
}

/// 一行里各占多宽，都连外边距。
fn shares<T>(children: &[Node<T>], room: f32, measure: &dyn Measure) -> Vec<f32> {
	let (mut left, mut parts) = (room, 0.0);
	let mut widths: Vec<f32> = children
		.iter()
		.map(|c| {
			if let Width::Fill(part) = c.width {
				parts += part;
				return 0.0;
			}
			let (width, _) = size(c, left.max(0.0), measure);
			left -= width;
			width
		})
		.collect();
	for (width, c) in widths.iter_mut().zip(children) {
		if let Width::Fill(part) = c.width {
			*width = left.max(0.0) * part / parts;
		}
	}
	widths
}

/// 从左到右放，放不下就换行，返回各自相对左上角的位置和总共多大。
fn wrapped<T>(children: &[Node<T>], (across, down): (f32, f32), room: f32, measure: &dyn Measure) -> (Vec<Area>, (f32, f32)) {
	let (mut x, mut y, mut tall, mut wide) = (0.0f32, 0.0f32, 0.0f32, 0.0f32);
	let places = children
		.iter()
		.map(|c| {
			let (w, h) = size(c, room, measure);
			if w == 0.0 {
				return Area::new(x, y, 0.0, 0.0);
			}
			if x > 0.0 && x + w > room + 0.01 {
				(x, y, tall) = (0.0, y + tall + down, 0.0);
			}
			let place = Area::new(x, y, w, h);
			wide = wide.max(x + w);
			tall = tall.max(h);
			x += w + across;
			place
		})
		.collect();
	(places, (wide, y + tall))
}

/// 在 `room` 里按靠哪边放，返回起点和长度。
fn along(align: Align, from: f32, room: f32, length: f32) -> (f32, f32) {
	match align {
		Align::Start => (from, length.min(room)),
		Align::Center => (from + ((room - length) / 2.0).max(0.0), length.min(room)),
		Align::End => (from + (room - length).max(0.0), length.min(room)),
		Align::Stretch => (from, room),
	}
}

/// 能点的一块是哪种控件。
fn sort<T>(node: &Node<T>) -> Sort {
	match node.back {
		Back::Button | Back::Accent => return Sort::Button,
		Back::Item(on) => return Sort::Item(on),
		Back::Tab(on) => return Sort::Tab(on),
		_ => {}
	}
	if let Kind::Row(children) = &node.kind {
		for c in children {
			match c.kind {
				Kind::Mark(Mark::Check(on)) => return Sort::Check(on),
				Kind::Mark(Mark::Radio(on)) => return Sort::Radio(on),
				_ => {}
			}
		}
	}
	Sort::Button
}

/// 里面全部的文字，图标字体的不算。
fn wording<T>(node: &Node<T>, into: &mut String) {
	match &node.kind {
		Kind::Text(words, _) if words.face != Face::Symbol => {
			if !into.is_empty() {
				into.push(' ');
			}
			into.push_str(&words.text);
		}
		Kind::Column(children) | Kind::Row(children) | Kind::Wrap(children, ..) | Kind::Stack(children) => children.iter().for_each(|c| wording(c, into)),
		Kind::Scroll(content) | Kind::Cover(content) => wording(content, into),
		_ => {}
	}
}

impl<T> Flow<'_, T> {
	/// `slot` 连外边距。
	fn place(&mut self, mut node: Node<T>, slot: Area, id: u64, around: Around) {
		if matches!(node.kind, Kind::Nothing) {
			return;
		}
		let area = slot.shrink(node.margin);
		let active = !matches!(node.role, Role::None);
		let around = Around {
			opacity: around.opacity * node.opacity * if node.back == Back::Card && around.enabled && !node.enabled { 0.5 } else { 1.0 },
			enabled: around.enabled && node.enabled,
			owner: if active { id } else { around.owner },
			..around
		};
		let name = match node.name.take() {
			Some(name) => name,
			None if matches!(node.role, Role::Press(_)) => {
				let mut name = String::new();
				wording(&node, &mut name);
				name
			}
			None if active => self.label.clone(),
			None => String::new(),
		};
		let role = std::mem::replace(&mut node.role, Role::None);
		if node.list {
			self.push(id, area, around, Shape::List, 0.0, (Role::None, name.clone(), None));
		}
		let first = self.out.items.len();
		let (live, aside, pointer, voice) = (node.live, node.aside, node.pointer, node.voice);
		let sort = if matches!(role, Role::Press(_)) { sort(&node) } else { Sort::Plain };
		if node.back != Back::None || active && matches!(node.kind, Kind::Column(_) | Kind::Row(_) | Kind::Wrap(..) | Kind::Stack(_) | Kind::Space | Kind::Scroll(_) | Kind::Cover(_) | Kind::Text(..) | Kind::Mark(_) | Kind::Picture(_) | Kind::Sketch(_)) {
			let shape = if node.back == Back::None { Shape::None } else { Shape::Back(node.back) };
			self.push(id, area, around, shape, node.corner, (role.clone(), name.clone(), node.tip.take()));
		} else if node.tip.is_some() && !matches!(node.kind, Kind::Combo | Kind::Slider | Kind::Edit(_)) {
			self.push(id, area, around, Shape::None, node.corner, (Role::None, name.clone(), node.tip.take()));
		}
		if let Some(item) = self.out.items.get_mut(first) {
			(item.sort, item.aside, item.pointer) = (sort, aside, pointer);
		}
		let inside = area.shrink(node.padding);
		let labels = (role, name, node.tip.take());
		let bare = || (Role::None, String::new(), None);
		match node.kind {
			Kind::Nothing | Kind::Space => {}
			Kind::Column(children) => self.column(children, inside, id, around),
			Kind::Row(children) => self.row(children, inside, id, around),
			Kind::Wrap(children, across, down) => {
				let (places, _) = wrapped(&children, (across, down), inside.width, self.measure);
				for (i, (c, place)) in children.into_iter().zip(places).enumerate() {
					let next = child(id, c.key, i);
					self.place(c, Area { x: inside.x + place.x, y: inside.y + place.y, ..place }, next, around);
				}
			}
			Kind::Stack(children) => {
				for (i, c) in children.into_iter().enumerate() {
					let align = c.align.unwrap_or(Align::Stretch);
					let (w, h) = size(&c, inside.width, self.measure);
					let ((x, w), (y, h)) = (along(align, inside.x, inside.width, w), along(align, inside.y, inside.height, h));
					let next = child(id, c.key, i);
					self.place(c, Area::new(x, y, w, h), next, around);
				}
			}
			Kind::Scroll(content) => {
				let (_, height) = size(&content, inside.width, self.measure);
				let furthest = (height - inside.height).max(0.0);
				let offset = self.offsets.get(&id).copied().unwrap_or(0.0).clamp(0.0, furthest);
				let next = child(id, content.key, 0);
				let slot = Area { y: inside.y - offset, height, ..inside };
				self.place(*content, slot, next, Around { clip: around.clip.intersect(inside), ..around });
				self.out.scrolls.push(Scrolled { id, view: inside.intersect(around.clip), content: height, offset });
			}
			Kind::Cover(content) => {
				for item in &mut self.out.items {
					(item.role, item.tip, item.covered) = (Role::None, None, true);
				}
				self.out.scrolls.clear();
				let next = child(id, content.key, 0);
				self.place(*content, inside, next, around);
			}
			Kind::Text(words, links) => {
				if words.face != Face::Symbol && !words.text.is_empty() {
					self.label.clone_from(&words.text);
				}
				let places: Vec<_> = links
					.into_iter()
					.enumerate()
					.map(|(i, (range, act))| {
						let name = String::from_utf16_lossy(&words.text.encode_utf16().skip(range.start as usize).take((range.end - range.start) as usize).collect::<Vec<_>>());
						// 平时没有下划线的链接，指着的时候才画。
						let span = words.spans.iter().find(|s| s.start == range.start && !s.underline);
						(child(id, None, i), self.measure.ranges(&words, inside.width, &range), act, name, span.and_then(|s| s.tone))
					})
					.collect();
				self.push(id, inside, around, Shape::Text(words), node.corner, bare());
				for (link, areas, act, name, quiet) in places {
					for part in areas {
						let area = Area { x: inside.x + part.x, y: inside.y + part.y, ..part };
						self.push(link, area, Around { owner: link, ..around }, quiet.map_or(Shape::None, Shape::Underline), 2.0, (Role::Press(act.clone()), name.clone(), None));
						self.out.items.last_mut().expect("刚放进去").sort = Sort::Link;
					}
				}
			}
			Kind::Mark(mark) => self.push(id, inside, around, Shape::Mark(mark), node.corner, bare()),
			Kind::Progress(done) => self.push(id, inside, around, Shape::Progress(done), node.corner, bare()),
			Kind::Picture(picture) => self.push(id, inside, around, Shape::Picture(picture), node.corner, bare()),
			Kind::Sketch(sketch) => self.push(id, inside, around, Shape::Sketch(sketch), node.corner, bare()),
			Kind::Combo | Kind::Slider => {
				// 样子单独记着，被对话框盖住、没有了角色以后还照原样画。
				let shape = match &labels.0 {
					Role::Choose { items, chosen, .. } => Shape::Combo(chosen.and_then(|c| items.get(c)).cloned()),
					Role::Slide { range, value, .. } => Shape::Slider(*range, *value),
					_ => Shape::None,
				};
				self.push(id, inside, around, shape, node.corner, labels);
			}
			Kind::Edit(field) => self.push(id, inside, around, Shape::Edit(field), node.corner, labels),
		}
		if let Some(item) = self.out.items.get_mut(first).filter(|_| live || voice.is_some()) {
			(item.live, item.voice) = (live, voice);
		}
	}

	fn push(&mut self, id: u64, area: Area, around: Around, shape: Shape, corner: f32, (role, name, tip): (Role<T>, String, Option<String>)) {
		let Around { clip, opacity, enabled, owner } = around;
		self.out.items.push(Placed { id, owner, area, clip, opacity, enabled, shape, corner, role, sort: Sort::Plain, name, tip, covered: false, live: false, aside: false, pointer: None, voice: None });
	}

	fn column(&mut self, children: Vec<Node<T>>, area: Area, id: u64, around: Around) {
		let sizes: Vec<_> = children.iter().map(|c| size(c, area.width, self.measure)).collect();
		let growing = children.iter().filter(|c| c.grow).count();
		let taken: f32 = children.iter().zip(&sizes).filter(|(c, _)| !c.grow).map(|(_, s)| s.1).sum();
		let share = (area.height - taken).max(0.0) / growing.max(1) as f32;
		let mut y = area.y;
		for (i, (c, (width, height))) in children.into_iter().zip(sizes).enumerate() {
			let height = if c.grow { share } else { height };
			let capped = matches!(c.width, Width::Fixed(_)) || c.most.0.is_finite();
			let align = match c.align.unwrap_or(Align::Stretch) {
				// 写死了宽度的拉不开，靠左放。
				Align::Stretch if capped => Align::Start,
				other => other,
			};
			let length = if c.align.is_none() && c.most.0.is_finite() && !matches!(c.width, Width::Fixed(_)) { area.width.min(c.most.0 + c.margin[0] + c.margin[2]) } else { width };
			let (x, width) = along(align, area.x, area.width, length);
			let next = child(id, c.key, i);
			self.place(c, Area::new(x, y, width, height), next, around);
			y += height;
		}
	}

	fn row(&mut self, children: Vec<Node<T>>, area: Area, id: u64, around: Around) {
		let widths = shares(&children, area.width, self.measure);
		let mut x = area.x;
		for (i, (c, width)) in children.into_iter().zip(widths).enumerate() {
			let (_, height) = size(&c, width, self.measure);
			let (y, height) = along(c.align.unwrap_or(Align::Center), area.y, area.height, height);
			let next = child(id, c.key, i);
			self.place(c, Area::new(x, y, width, height), next, around);
			x += width;
		}
	}
}

/// 滑块上的一点对应的值。`area` 是整个控件。
pub fn slid(range: &super::Range, area: Area, x: f32) -> f64 {
	let part = f64::from(((x - area.x - THUMB / 2.0) / (area.width - THUMB).max(1.0)).clamp(0.0, 1.0));
	stepped(range, range.from + part * (range.to - range.from))
}

/// 取最近的一格。
pub fn stepped(range: &super::Range, value: f64) -> f64 {
	let steps = ((value - range.from) / range.step).round();
	(range.from + steps * range.step).clamp(range.from, range.to)
}

/// 滑块的圆点有多大。
pub const THUMB: f32 = 20.0;

/// 圆点的中心在哪里。
pub fn thumb(range: &super::Range, area: Area, value: f64) -> f32 {
	let part = ((value - range.from) / (range.to - range.from)).clamp(0.0, 1.0) as f32;
	area.x + THUMB / 2.0 + part * (area.width - THUMB).max(0.0)
}

#[cfg(test)]
mod tests {
	use super::super::*;
	use super::*;

	/// 每个字和字号一样宽，一行是字号的 1.5 倍高。
	struct Square;

	impl Measure for Square {
		fn text(&self, words: &Words, room: f32) -> (f32, f32) {
			let count = words.text.chars().count() as f32;
			let across = if words.wrap { (room / words.size).floor().max(1.0).min(count) } else { count };
			(across * words.size, (count / across.max(1.0)).ceil().max(1.0) * words.size * 1.5)
		}

		fn ranges(&self, words: &Words, _: f32, range: &std::ops::Range<u32>) -> Vec<Area> {
			vec![Area::new(range.start as f32 * words.size, 0.0, (range.end - range.start) as f32 * words.size, words.size * 1.5)]
		}
	}

	fn laid(root: Node<u32>, size: (f32, f32)) -> Layout<u32> {
		lay(root, size, &Square, &HashMap::new())
	}

	fn areas(layout: &Layout<u32>) -> Vec<Area> {
		layout.items.iter().map(|i| i.area).collect()
	}

	/// 不同层、不同序号的编号都不一样。撞上的两块会一起滚动、一起变成焦点。
	#[test]
	fn numbers_never_collide() {
		let mut seen = std::collections::HashSet::new();
		let mut level = vec![0u64];
		for _ in 0..4 {
			level = level.iter().flat_map(|&parent| (0..16).map(move |i| child(parent, None, i)).chain((0..4).map(move |k| child(parent, Some(k), 0)))).collect();
			assert!(level.iter().all(|&id| seen.insert(id)));
		}
	}

	#[test]
	fn column_stacks_and_row_shares() {
		let root = column(vec![text("一二").size(10.0), row(vec![text("三").size(10.0).fill(), text("四五").size(10.0)]).margin(0.0, 5.0, 0.0, 0.0)]);
		let out = laid(root, (100.0, 100.0));
		assert_eq!(areas(&out), [Area::new(0.0, 0.0, 100.0, 15.0), Area::new(0.0, 20.0, 80.0, 15.0), Area::new(80.0, 20.0, 20.0, 15.0)]);
	}

	#[test]
	fn text_wraps_in_what_is_left() {
		let out = laid(row(vec![text("一二三四五六").size(10.0).fill(), space(60.0, 10.0)]), (100.0, 100.0));
		// 只剩 40 宽，六个字要两行，比旁边的高，上下居中放。
		assert_eq!(areas(&out)[0], Area::new(0.0, 35.0, 40.0, 30.0));
	}

	#[test]
	fn growing_child_takes_the_rest() {
		let out = laid(column(vec![text("一").size(10.0), scroll(space(50.0, 500.0).back(Back::Card)).growing(), text("二").size(10.0)]), (100.0, 100.0));
		assert_eq!(areas(&out)[2], Area::new(0.0, 85.0, 100.0, 15.0));
		assert_eq!(out.scrolls[0].view, Area::new(0.0, 15.0, 100.0, 70.0));
		assert_eq!(out.scrolls[0].furthest(), 430.0);
		assert_eq!(out.items[1].visible().height, 70.0);
	}

	#[test]
	fn scrolling_moves_the_content_and_stops_at_the_end() {
		let root = || scroll(space(50.0, 300.0).back(Back::Card));
		let id = laid(root(), (100.0, 100.0)).scrolls[0].id;
		let moved = |by: f32| lay(root(), (100.0, 100.0), &Square, &HashMap::from([(id, by)]));
		assert_eq!(moved(40.0).items[0].area.y, -40.0);
		assert_eq!(moved(900.0).items[0].area.y, -200.0);
		assert_eq!(moved(900.0).scrolls[0].offset, 200.0);
	}

	#[test]
	fn wrap_starts_a_new_line() {
		let out = laid(wrap((0..3).map(|_| space(40.0, 10.0).back(Back::Card)).collect(), 5.0, 2.0), (100.0, 100.0));
		assert_eq!(areas(&out), [Area::new(0.0, 0.0, 40.0, 10.0), Area::new(45.0, 0.0, 40.0, 10.0), Area::new(0.0, 12.0, 40.0, 10.0)]);
	}

	#[test]
	fn hidden_nodes_keep_the_others_identity() {
		let root = |shown: bool| column(vec![button::<u32>("甲", |_| {}).when(shown), button("乙", |_| {})]);
		let id = |out: Layout<u32>| out.items.iter().find(|i| i.name == "乙").unwrap().id;
		assert_eq!(id(laid(root(true), (100.0, 100.0))), id(laid(root(false), (100.0, 100.0))));
	}

	#[test]
	fn keyed_nodes_keep_identity_when_moved() {
		let root = |order: [u64; 2]| column(order.map(|k| button::<u32>(k.to_string(), |_| {}).keyed(k)).into());
		let id = |out: Layout<u32>| out.items.iter().find(|i| i.name == "2").unwrap().id;
		assert_eq!(id(laid(root([1, 2]), (100.0, 100.0))), id(laid(root([2, 1]), (100.0, 100.0))));
	}

	#[test]
	fn cover_takes_over_the_window() {
		let out = laid(stack(vec![button("后面", |_| {}), cover(button("前面", |_| {}).at(Align::Center))]), (100.0, 100.0));
		let live: Vec<&str> = out.items.iter().filter(|i| i.focusable()).map(|i| &*i.name).collect();
		assert_eq!(live, ["前面"]);
	}

	#[test]
	fn controls_are_named_after_the_label_before_them() {
		let out = laid(row(vec![text("语言").fill(), combo(["甲", "乙"], Some(0), |_, _| {}).fixed(50.0)]), (200.0, 40.0));
		assert_eq!(out.items.last().unwrap().name, "语言");
	}

	#[test]
	fn links_get_their_own_place() {
		let act: Act<u32> = Rc::new(|n| *n += 1);
		let out = laid(linked(vec![("看".into(), None), ("官网".into(), Some(act))]), (200.0, 40.0));
		let link = out.items.last().unwrap();
		assert_eq!((link.area, &*link.name), (Area::new(12.0, 0.0, 24.0, 18.0), "官网"));
	}

	#[test]
	fn disabling_a_card_reaches_inside() {
		let out = laid(column(vec![button("甲", |_| {})]).back(Back::Card).enabled(false), (100.0, 100.0));
		assert!(out.items.iter().all(|i| !i.enabled && i.opacity == 0.5));
	}

	#[test]
	fn slider_snaps_to_steps() {
		let range = super::super::Range { from: 100.0, to: 2000.0, step: 100.0 };
		let area = Area::new(10.0, 0.0, 210.0, 32.0);
		assert_eq!(slid(&range, area, 0.0), 100.0);
		assert_eq!(slid(&range, area, 500.0), 2000.0);
		assert_eq!(slid(&range, area, thumb(&range, area, 700.0) + 2.0), 700.0);
	}

	#[test]
	fn stretching_respects_the_widest() {
		let out = laid(column(vec![column(vec![]).back(Back::Card).at_most(60.0, 99.0).tall(10.0)]), (100.0, 100.0));
		assert_eq!(areas(&out)[0].width, 60.0);
	}
}
