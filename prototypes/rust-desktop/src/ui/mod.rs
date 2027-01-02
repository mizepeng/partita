//! 自己画的控件，设置窗口和各个对话框都用它。
//!
//! 界面的状态变了，就按状态重新搭一棵 [`Node`]。[`layout`] 把它摊平成从下到上的一列 [`layout::Placed`]，
//! 绘制、点击和键盘焦点都照这一列来，所以不用逐个控件去改。尺寸和颜色与 WPF 的 Fluent 主题一致，单位都是 DIP。

pub mod backdrop;
pub mod coat;
pub mod edit;
pub mod layout;
pub mod paint;
pub mod theme;
pub mod window;

use std::rc::Rc;
use std::sync::Arc;

use windows::core::PCWSTR;

use crate::hotkey::Hotkey;
pub use paint::{Canvas, Picture, boxes};
pub use theme::Tone;

/// 点了以后做什么。
pub type Act<T> = Rc<dyn Fn(&mut T)>;
/// 选了或者填了以后做什么，后一项是新的值。
pub type Given<T, V> = Rc<dyn Fn(&mut T, V)>;
/// 自己画的一块。
pub type Sketch = Rc<dyn Fn(&Canvas, Area) -> windows::core::Result<()>>;

/// 左、上、右、下。
pub type Edges = [f32; 4];

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Area {
	pub x: f32,
	pub y: f32,
	pub width: f32,
	pub height: f32,
}

impl Area {
	pub const fn new(x: f32, y: f32, width: f32, height: f32) -> Self {
		Self { x, y, width, height }
	}

	pub fn right(&self) -> f32 {
		self.x + self.width
	}

	pub fn bottom(&self) -> f32 {
		self.y + self.height
	}

	pub fn contains(&self, x: f32, y: f32) -> bool {
		x >= self.x && y >= self.y && x < self.right() && y < self.bottom()
	}

	/// 两块共同的部分，没有时宽或高是 0。
	pub fn intersect(&self, other: Self) -> Self {
		let (x, y) = (self.x.max(other.x), self.y.max(other.y));
		Self { x, y, width: (self.right().min(other.right()) - x).max(0.0), height: (self.bottom().min(other.bottom()) - y).max(0.0) }
	}

	pub fn is_empty(&self) -> bool {
		self.width <= 0.0 || self.height <= 0.0
	}

	/// 四周各缩进去一些。
	pub fn shrink(&self, [left, top, right, bottom]: Edges) -> Self {
		Self { x: self.x + left, y: self.y + top, width: (self.width - left - right).max(0.0), height: (self.height - top - bottom).max(0.0) }
	}

	pub fn inflate(&self, by: f32) -> Self {
		Self { x: self.x - by, y: self.y - by, width: self.width + 2.0 * by, height: self.height + 2.0 * by }
	}

	pub fn middle(&self) -> (f32, f32) {
		(self.x + self.width / 2.0, self.y + self.height / 2.0)
	}
}

/// 在一行里占多宽。
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Width {
	#[default]
	Auto,
	Fixed(f32),
	/// 按比例分剩下的宽度。
	Fill(f32),
}

/// 比给的地方小的时候靠哪里。在一列里说的是左右，在一行里说的是上下。
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Align {
	Start,
	Center,
	End,
	Stretch,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Face {
	/// 系统的界面字体。
	#[default]
	Interface,
	/// 图标字体。
	Symbol,
	/// 等宽字体。
	Mono,
}

/// 文字里的一段用别的样子，位置按 UTF-16 算。
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Span {
	pub start: u32,
	pub end: u32,
	pub tone: Option<Tone>,
	pub bold: bool,
	pub italic: bool,
	pub underline: bool,
	/// 用等宽字体。
	pub mono: bool,
	/// 字的后面垫一块颜色。
	pub shade: Option<Tone>,
}

/// 一段要画的文字。
#[derive(Clone, Debug, PartialEq)]
pub struct Words {
	pub text: String,
	pub spans: Vec<Span>,
	pub size: f32,
	/// 字重，400 是正常，600 是半粗。
	pub weight: i32,
	pub tone: Tone,
	pub face: Face,
	/// 用指定的字体，不用 `face`。
	pub family: Option<String>,
	pub align: Align,
	pub wrap: bool,
	/// 放不下时最后加省略号。
	pub trim: bool,
	/// 每行多高，不写就按字体来。
	pub line: Option<f32>,
	/// 模糊到什么程度，后一项是鼠标指着所在的控件时露出来。
	pub blurred: Option<(u8, bool)>,
	/// 字和字之间另外空多少。
	pub spacing: f32,
	/// 斜着铺一层香槟金的渐变，写明铺多大。高对比度主题下不铺。
	pub gilded: Option<(f32, f32)>,
}

impl Words {
	pub fn new(text: impl Into<String>, size: f32) -> Self {
		Self {
			text: text.into(),
			spans: Vec::new(),
			size,
			weight: 400,
			tone: Tone::Primary,
			face: Face::Interface,
			family: None,
			align: Align::Start,
			wrap: true,
			trim: false,
			line: None,
			blurred: None,
			spacing: 0.0,
			gilded: None,
		}
	}
}

/// 控件里的小图形。
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Mark {
	/// 勾选框，空的是不确定。
	Check(Option<bool>),
	Radio(bool),
}

/// 垫在内容下面的底。按钮这类的样子跟着鼠标变，看的是最近的一层能点的。
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Back {
	#[default]
	None,
	Card,
	Button,
	Accent,
	/// 平时透明，鼠标停在上面才显出来。
	Subtle,
	/// 导航和列表里的一项，选中时是强调色。
	Item(bool),
	/// 搜索结果的一行，选中时深一点。
	Row(bool),
	/// 标签栏里的一个标签。
	Tab(bool),
	/// 下拉列表、对话框那样浮在上面的一块。
	Popup,
	/// 单独浮在屏幕上的一块，影子深一些、宽一些。
	Floating,
	/// 盖住后面内容的一层。
	Smoke,
	/// 一块颜色，有没有边框。
	Fill(Tone, bool),
	/// 自己配色的按钮，依次是平时、鼠标停在上面、按着。
	Shade([theme::Color; 3]),
	/// 一条细线。
	Line,
}

pub struct Node<T> {
	pub kind: Kind<T>,
	pub role: Role<T>,
	pub margin: Edges,
	pub padding: Edges,
	pub width: Width,
	pub height: Option<f32>,
	pub least: (f32, f32),
	pub most: (f32, f32),
	pub align: Option<Align>,
	pub back: Back,
	pub corner: f32,
	pub opacity: f32,
	pub enabled: bool,
	/// 在一列里占满剩下的高度。
	pub grow: bool,
	pub tip: Option<String>,
	/// 给屏幕阅读器和自动检查用的名字，不写就用里面的文字。
	pub name: Option<String>,
	/// 只用鼠标点，键盘的焦点不过来。
	pub aside: bool,
	/// 鼠标停在上面时的指针。不写的话，链接是小手，文本框是竖线，别的是箭头。
	pub pointer: Option<PCWSTR>,
	/// 同一层里的次序会变时，用它认出是同一个。
	pub key: Option<u64>,
	/// 里面的各项是一个列表，`name` 是它的名字。只给屏幕阅读器看。
	pub list: bool,
	/// 文字变了，屏幕阅读器马上念出来。
	pub live: bool,
	/// 自己画、自己处理鼠标的一块里有什么。只给屏幕阅读器看。
	pub voice: Option<Voice<T>>,
}

/// 自己画的一块怎么告诉屏幕阅读器。
pub struct Voice<T> {
	pub say: fn(&T) -> Aloud,
	/// 选中第几个列表的第几项，最后一个是要不要接着打开它。
	pub pick: fn(&mut T, (usize, usize), bool),
}

impl<T> Clone for Voice<T> {
	fn clone(&self) -> Self {
		*self
	}
}

impl<T> Copy for Voice<T> {}

/// 自己画的一块里有什么。
#[derive(Clone, Debug, Default)]
pub struct Aloud {
	/// 能逐字读的正文，UTF-16。
	pub words: Option<Arc<[u16]>>,
	pub lists: Vec<Lines>,
}

#[derive(Clone, Debug, Default)]
pub struct Lines {
	pub name: String,
	/// 按上下键走的是它，选着的一项算有焦点。
	pub main: bool,
	/// 在窗口里的哪里，超出去的看不见。
	pub area: Area,
	pub lines: Vec<Line>,
}

#[derive(Clone, Debug, Default)]
pub struct Line {
	pub name: String,
	pub help: String,
	pub area: Area,
	pub chosen: bool,
}

pub enum Kind<T> {
	/// 什么也不放，也不占地方。留着是为了不打乱后面的次序。
	Nothing,
	/// 只占地方。
	Space,
	Column(Vec<Node<T>>),
	Row(Vec<Node<T>>),
	/// 从左到右放，放不下就换行。两个数是左右和上下的间隔。
	Wrap(Vec<Node<T>>, f32, f32),
	/// 都放在同一块地方，后面的盖住前面的。
	Stack(Vec<Node<T>>),
	/// 装不下时可以上下滚动。
	Scroll(Box<Node<T>>),
	/// 盖在前面全部内容上，前面的都点不到了。
	Cover(Box<Node<T>>),
	/// 文字，和里面各段链接。
	Text(Words, Vec<(std::ops::Range<u32>, Act<T>)>),
	Mark(Mark),
	/// 下拉框收起时的样子，内容看它的角色。
	Combo,
	Slider,
	/// 文本框里的文字和提示。
	Edit(Box<Field>),
	/// 进度条，空的是不知道做了多少。
	Progress(Option<f32>),
	Picture(Rc<Picture>),
	Sketch(Sketch),
}

/// 文本框的样子。
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Field {
	pub text: String,
	/// 空着时显示的提示。
	pub hint: String,
	/// 几行高，1 行的不能换行。
	pub lines: usize,
	/// 打成圆点。
	pub secret: bool,
	pub centered: bool,
	/// 只能看和复制。
	pub fixed: bool,
	/// 最多多少个字符，0 是不限。
	pub limit: usize,
	/// 没有底和边，字大一些，自己就是一整行。
	pub bare: bool,
	/// 等宽字体。
	pub mono: bool,
	/// 能写几行，但是回车直接用上，Shift+回车才换行。
	pub submits: bool,
	/// 字的左右再让出多少，给叠在上面的图标和按钮。
	pub inset: (f32, f32),
}

/// 一次按下、移动或者松开，也可能只是鼠标移过，位置相对这一块的左上角。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Touch {
	pub phase: Phase,
	pub x: f32,
	pub y: f32,
	pub area: Area,
	/// 连着按了几下，从 1 到 3 循环。
	pub clicks: u32,
	pub shift: bool,
	pub control: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
	Down,
	Move,
	Up,
	/// 没有按着，鼠标在上面移动。
	Hover,
	/// 没有按着，鼠标移走了。
	Leave,
}

/// 能点的一块是哪种控件，屏幕阅读器和键盘操作要分清。
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Sort {
	#[default]
	Plain,
	Button,
	Check(Option<bool>),
	Radio(bool),
	Item(bool),
	Tab(bool),
	Link,
}

/// 滑块的范围。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Range {
	pub from: f64,
	pub to: f64,
	pub step: f64,
}

/// 点它、拖它或者对着它按键会怎样。
pub enum Role<T> {
	None,
	Press(Act<T>),
	/// 下拉框：各项的文字、选中第几项。
	Choose { items: Rc<Vec<Item>>, chosen: Option<usize>, act: Given<T, usize> },
	/// 滑块。拖动时一直调用，后一项是松手了没有。
	Slide { range: Range, value: f64, act: Given<T, (f64, bool)> },
	/// 文本框：改了以后、按了回车以后、焦点离开以后。
	Write { act: Given<T, String>, enter: Option<Act<T>>, left: Option<Act<T>> },
	/// 按下一组快捷键录进来。
	Keys { act: Given<T, Hotkey> },
	/// 自己处理按下、拖动和鼠标移过。
	Touch(Given<T, Touch>),
}

impl<T> Clone for Role<T> {
	fn clone(&self) -> Self {
		match self {
			Self::None => Self::None,
			Self::Press(act) => Self::Press(act.clone()),
			Self::Choose { items, chosen, act } => Self::Choose { items: items.clone(), chosen: *chosen, act: act.clone() },
			Self::Slide { range, value, act } => Self::Slide { range: *range, value: *value, act: act.clone() },
			Self::Write { act, enter, left } => Self::Write { act: act.clone(), enter: enter.clone(), left: left.clone() },
			Self::Keys { act } => Self::Keys { act: act.clone() },
			Self::Touch(act) => Self::Touch(act.clone()),
		}
	}
}

/// 下拉框里的一项。
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Item {
	pub text: String,
	pub disabled: bool,
	/// 用这种字体显示自己的名字。
	pub family: Option<String>,
}

impl<T> Default for Node<T> {
	fn default() -> Self {
		Self {
			kind: Kind::Nothing,
			role: Role::None,
			margin: [0.0; 4],
			padding: [0.0; 4],
			width: Width::Auto,
			height: None,
			least: (0.0, 0.0),
			most: (f32::INFINITY, f32::INFINITY),
			align: None,
			back: Back::None,
			corner: 4.0,
			opacity: 1.0,
			enabled: true,
			grow: false,
			tip: None,
			name: None,
			aside: false,
			pointer: None,
			key: None,
			list: false,
			live: false,
			voice: None,
		}
	}
}

fn of<T>(kind: Kind<T>) -> Node<T> {
	Node { kind, ..Default::default() }
}

pub fn nothing<T>() -> Node<T> {
	of(Kind::Nothing)
}

pub fn space<T>(width: f32, height: f32) -> Node<T> {
	Node { width: Width::Fixed(width), height: Some(height), ..of(Kind::Space) }
}

pub fn column<T>(children: Vec<Node<T>>) -> Node<T> {
	of(Kind::Column(children))
}

pub fn row<T>(children: Vec<Node<T>>) -> Node<T> {
	of(Kind::Row(children))
}

pub fn wrap<T>(children: Vec<Node<T>>, across: f32, down: f32) -> Node<T> {
	of(Kind::Wrap(children, across, down))
}

pub fn stack<T>(children: Vec<Node<T>>) -> Node<T> {
	of(Kind::Stack(children))
}

pub fn scroll<T>(child: Node<T>) -> Node<T> {
	of(Kind::Scroll(Box::new(child)))
}

pub fn cover<T>(child: Node<T>) -> Node<T> {
	of(Kind::Cover(Box::new(child)))
}

pub fn text<T>(text: impl Into<String>) -> Node<T> {
	of(Kind::Text(Words::new(text, 12.0), Vec::new()))
}

/// 图标字体里的一个字。
pub fn glyph<T>(symbol: char, size: f32) -> Node<T> {
	of(Kind::Text(Words { face: Face::Symbol, wrap: false, ..Words::new(symbol, size) }, Vec::new()))
}

pub fn sketch<T>(width: f32, height: f32, draw: Sketch) -> Node<T> {
	Node { width: Width::Fixed(width), height: Some(height), ..of(Kind::Sketch(draw)) }
}

pub fn picture<T>(picture: Rc<Picture>, width: f32, height: f32) -> Node<T> {
	Node { width: Width::Fixed(width), height: Some(height), ..of(Kind::Picture(picture)) }
}

/// 宽度占满，高度按图片的比例来。
pub fn fitted<T>(picture: Rc<Picture>) -> Node<T> {
	of(Kind::Picture(picture))
}

/// 一条横线。
pub fn line<T>() -> Node<T> {
	Node { height: Some(1.0), back: Back::Line, corner: 0.0, ..of(Kind::Space) }
}

/// 能点的一块，里面放什么都行。
pub fn press<T>(content: Node<T>, act: impl Fn(&mut T) + 'static) -> Node<T> {
	Node { role: Role::Press(Rc::new(act)), ..content }
}

fn plate<T>(content: Node<T>, back: Back, act: impl Fn(&mut T) + 'static) -> Node<T> {
	Node { back, padding: [12.0, 6.0, 12.0, 7.0], ..press(stack(vec![content.at(Align::Center)]), act) }
}

pub fn button<T>(label: impl Into<String>, act: impl Fn(&mut T) + 'static) -> Node<T> {
	plate(text(label).unwrapped(), Back::Button, act)
}

/// 用强调色的主要按钮。
pub fn accent_button<T>(label: impl Into<String>, act: impl Fn(&mut T) + 'static) -> Node<T> {
	plate(text(label).unwrapped().tone(Tone::OnAccent), Back::Accent, act)
}

pub fn icon_button<T>(symbol: char, name: impl Into<String>, act: impl Fn(&mut T) + 'static) -> Node<T> {
	plate(glyph(symbol, 12.0), Back::Button, act).named(name)
}

/// 勾选框，`on` 为空是不确定。点了以后是 `act` 决定变成什么。
pub fn check<T>(on: impl Into<Option<bool>>, content: Node<T>, act: impl Fn(&mut T) + 'static) -> Node<T> {
	let mark = of(Kind::Mark(Mark::Check(on.into())));
	let content = Node { width: Width::Fill(1.0), ..content.margin(8.0, 0.0, 0.0, 0.0) };
	Node { least: (0.0, 32.0), padding: [1.0, 4.5, 1.0, 4.5], ..press(row(vec![mark, content]), act) }
}

pub fn radio<T>(on: bool, content: Node<T>, act: impl Fn(&mut T) + 'static) -> Node<T> {
	let mark = of(Kind::Mark(Mark::Radio(on)));
	let content = Node { width: Width::Fill(1.0), ..content.margin(8.0, 0.0, 0.0, 0.0) };
	Node { least: (0.0, 32.0), ..press(row(vec![mark, content]), act) }
}

pub fn combo<T>(items: impl IntoIterator<Item = impl Into<String>>, chosen: Option<usize>, act: impl Fn(&mut T, usize) + 'static) -> Node<T> {
	combo_of(items.into_iter().map(|t| Item { text: t.into(), ..Default::default() }).collect(), chosen, act)
}

pub fn combo_of<T>(items: Vec<Item>, chosen: Option<usize>, act: impl Fn(&mut T, usize) + 'static) -> Node<T> {
	Node { height: Some(32.0), role: Role::Choose { items: Rc::new(items), chosen, act: Rc::new(act) }, ..of(Kind::Combo) }
}

pub fn slider<T>(from: f64, to: f64, step: f64, value: f64, act: impl Fn(&mut T, (f64, bool)) + 'static) -> Node<T> {
	Node { height: Some(32.0), role: Role::Slide { range: Range { from, to, step }, value, act: Rc::new(act) }, ..of(Kind::Slider) }
}

pub fn field<T>(field: Field, act: impl Fn(&mut T, String) + 'static) -> Node<T> {
	let height = if field.lines > 1 { 13.0 + 16.0 * field.lines as f32 } else { 32.0 };
	Node { height: Some(height), role: Role::Write { act: Rc::new(act), enter: None, left: None }, ..of(Kind::Edit(Box::new(field))) }
}

/// 录快捷键的框，`shown` 是现在的快捷键或者提示。
pub fn keys<T>(shown: String, hint: String, act: impl Fn(&mut T, Hotkey) + 'static) -> Node<T> {
	let field = Field { text: shown, hint, lines: 1, centered: true, fixed: true, ..Default::default() };
	Node { height: Some(32.0), role: Role::Keys { act: Rc::new(act) }, ..of(Kind::Edit(Box::new(field))) }
}

pub fn progress<T>(done: Option<f32>) -> Node<T> {
	Node { height: Some(4.0), ..of(Kind::Progress(done)) }
}

/// 文字里带链接：依次是文字和点了做什么，普通文字没有后一项。
pub fn linked<T>(parts: Vec<(String, Option<Act<T>>)>) -> Node<T> {
	let mut words = Words::new("", 12.0);
	let mut links = Vec::new();
	let mut at = 0;
	for (part, act) in parts {
		let end = at + part.encode_utf16().count() as u32;
		if let Some(act) = act {
			words.spans.push(Span { start: at, end, tone: Some(Tone::Link), underline: true, ..Default::default() });
			links.push((at..end, act));
		}
		words.text.push_str(&part);
		at = end;
	}
	of(Kind::Text(words, links))
}

pub fn link<T>(label: impl Into<String>, act: impl Fn(&mut T) + 'static) -> Node<T> {
	linked(vec![(label.into(), Some(Rc::new(act) as Act<T>))])
}

impl<T> Node<T> {
	/// 不成立时什么也不放。
	pub fn when(self, shown: bool) -> Self {
		if shown { self } else { nothing() }
	}

	pub fn margin(self, left: f32, top: f32, right: f32, bottom: f32) -> Self {
		Self { margin: [left, top, right, bottom], ..self }
	}

	pub fn padding(self, left: f32, top: f32, right: f32, bottom: f32) -> Self {
		Self { padding: [left, top, right, bottom], ..self }
	}

	pub fn fixed(self, width: f32) -> Self {
		Self { width: Width::Fixed(width), ..self }
	}

	pub fn fill(self) -> Self {
		self.share(1.0)
	}

	/// 和同一行里别的按比例分剩下的宽度。
	pub fn share(self, part: f32) -> Self {
		Self { width: Width::Fill(part), ..self }
	}

	pub fn tall(self, height: f32) -> Self {
		Self { height: Some(height), ..self }
	}

	pub fn at_least(self, width: f32, height: f32) -> Self {
		Self { least: (width, height), ..self }
	}

	pub fn at_most(self, width: f32, height: f32) -> Self {
		Self { most: (width, height), ..self }
	}

	pub fn at(self, align: Align) -> Self {
		Self { align: Some(align), ..self }
	}

	pub fn growing(self) -> Self {
		Self { grow: true, ..self }
	}

	pub fn back(self, back: Back) -> Self {
		Self { back, ..self }
	}

	pub fn corner(self, corner: f32) -> Self {
		Self { corner, ..self }
	}

	pub fn faint(self, opacity: f32) -> Self {
		Self { opacity: self.opacity * opacity, ..self }
	}

	pub fn enabled(self, enabled: bool) -> Self {
		Self { enabled, ..self }
	}

	pub fn tip(self, tip: impl Into<String>) -> Self {
		Self { tip: Some(tip.into()), ..self }
	}

	pub fn named(self, name: impl Into<String>) -> Self {
		Self { name: Some(name.into()), ..self }
	}

	/// 点它的时候，键盘的焦点留在原来的地方。
	pub fn aside(self) -> Self {
		Self { aside: true, ..self }
	}

	pub fn pointer(self, pointer: PCWSTR) -> Self {
		Self { pointer: Some(pointer), ..self }
	}

	/// 里面的各项是叫这个名字的列表。
	pub fn list(self, name: impl Into<String>) -> Self {
		Self { list: true, ..self.named(name) }
	}

	pub fn live(self) -> Self {
		Self { live: true, ..self }
	}


	pub fn keyed(self, key: u64) -> Self {
		Self { key: Some(key), ..self }
	}

	/// 在文本框里按回车。
	pub fn entered(mut self, act: impl Fn(&mut T) + 'static) -> Self {
		if let Role::Write { enter, .. } = &mut self.role {
			*enter = Some(Rc::new(act));
		}
		self
	}

	/// 焦点离开了文本框。
	pub fn left(mut self, act: impl Fn(&mut T) + 'static) -> Self {
		if let Role::Write { left, .. } = &mut self.role {
			*left = Some(Rc::new(act));
		}
		self
	}

	fn write(mut self, change: impl FnOnce(&mut Words)) -> Self {
		if let Kind::Text(words, _) = &mut self.kind {
			change(words);
		}
		self
	}

	pub fn size(self, size: f32) -> Self {
		self.write(|w| w.size = size)
	}

	/// 半粗。
	pub fn bold(self) -> Self {
		self.write(|w| w.weight = 600)
	}

	pub fn tone(self, tone: Tone) -> Self {
		self.write(|w| w.tone = tone)
	}

	pub fn line_height(self, line: f32) -> Self {
		self.write(|w| w.line = Some(line))
	}

	/// 只有一行，放不下时加省略号。
	pub fn trimmed(self) -> Self {
		self.write(|w| (w.wrap, w.trim) = (false, true))
	}

	pub fn unwrapped(self) -> Self {
		self.write(|w| w.wrap = false)
	}

	pub fn aligned(self, align: Align) -> Self {
		self.write(|w| w.align = align)
	}

	pub fn spaced(self, spacing: f32) -> Self {
		self.write(|w| w.spacing = spacing)
	}

	pub fn gilded(self, size: (f32, f32)) -> Self {
		self.write(|w| w.gilded = Some(size))
	}

	/// 里面的链接用这种颜色，鼠标指着才有下划线。
	pub fn quiet_links(self, tone: Tone) -> Self {
		self.write(|w| w.spans.iter_mut().for_each(|s| (s.tone, s.underline) = (Some(tone), false)))
	}
}
