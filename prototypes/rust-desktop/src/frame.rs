//! 一个分区里怎么排：标题栏在哪边、按钮和标签在哪里、图标怎么排、鼠标落在哪里。
//!
//! 尺寸取自 WPF 版 `Views/FenceWindow.xaml`，取整也和它一样，正好一半时取偶数：差一两个像素，换过来时一行就可能少排一个。坐标除非另外说明，都相对分区展开时的左上角，单位是物理像素。

use crate::model::{Button, Metrics, Point, Rect, Spot};
use crate::settings::icons::IconLayout;
use crate::settings::{FenceView, RollEdge};

/// 影响排布的设置。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Style {
	/// 标题栏在哪边，卷起时收向那边。
	pub edge: RollEdge,
	/// 不显示标题栏，内容占满整个分区。
	pub bare: bool,
	/// 收起以后整个藏起来，鼠标停一会儿才露出来。
	pub hides: bool,
	pub view: FenceView,
	/// 图标视图里图标的大小和间距。
	pub icons: IconLayout,
	/// 图标取的是多大的，DIP。正在预览时和画出来的不一样大。
	pub source: i32,
	/// 名称的字号，DIP。间距调小时名称要留多宽跟着它走。
	pub font: f32,
	/// 图标视图显示名称。
	pub names: bool,
	/// 图标放在自己记下的格子里。
	pub free: bool,
	/// 详细信息视图里修改日期、类型、大小三列的宽度，DIP。
	pub columns: [f32; 3],
	/// 详细信息视图按第几列排序，是不是反过来。
	pub sorted: Option<(usize, bool)>,
	/// 标签平分标题栏。
	pub fill: bool,
	/// 标签不平分时靠右。
	pub right: bool,
	/// 映射分区多一个筛选按钮。
	pub filter: bool,
	/// 进了子文件夹，标题前面有返回按钮。
	pub back: bool,
}

impl Default for Style {
	fn default() -> Self {
		Self { edge: RollEdge::Top, bare: false, hides: false, view: FenceView::Icons, icons: IconLayout::DEFAULT, source: IconLayout::DEFAULT.size, font: 12.0, names: true, free: false, columns: [140.0, 110.0, 80.0], sorted: None, fill: true, right: false, filter: false, back: false }
	}
}

/// 正拖着哪几条边调整大小。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Sides {
	pub left: bool,
	pub top: bool,
	pub right: bool,
	pub bottom: bool,
}

impl Sides {
	pub const fn any(self) -> bool {
		self.left || self.top || self.right || self.bottom
	}
}

/// 一个分区的形状。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Frame {
	/// 展开时的大小。
	pub size: (i32, i32),
	pub style: Style,
	pub metrics: Metrics,
}

/// 图标排好以后各自的格子，坐标相对内容的左上角，不算滚动。
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Flow {
	pub cells: Vec<Rect>,
	/// 全部内容多高。
	pub height: i32,
	/// 展开的完整名称伸到了哪里，没有展开的是 0。只让滚动的范围变长，格子不动。
	pub below: i32,
	/// 自由摆放时格子的大小。
	pub free: Option<(i32, i32)>,
}

impl Flow {
	/// 能滚动的内容多高，算上展开的名称。
	const fn extent(&self) -> i32 {
		if self.below > self.height { self.below } else { self.height }
	}
}

fn round(value: f64) -> i32 {
	value.round_ties_even() as i32
}

/// 详细信息视图里一列的横向范围，相对一行的左上角。
pub type Column = (i32, i32);

impl Frame {
	fn px(&self, dip: f32) -> i32 {
		(dip * self.metrics.scale).round_ties_even() as i32
	}

	fn scale(&self) -> f64 {
		f64::from(self.metrics.scale)
	}

	/// 标题栏竖放。
	pub const fn vertical(&self) -> bool {
		matches!(self.style.edge, RollEdge::Left | RollEdge::Right)
	}

	/// 收起以后那一条的厚度，标题栏加两侧的边框。各自取整再相加，和展开时标题栏的位置才对得上。
	pub const fn strip(&self) -> i32 {
		self.metrics.title + 2 * self.metrics.border
	}

	/// 沿着收起方向展开有多长。
	pub const fn extent(&self) -> i32 {
		if self.vertical() { self.size.0 } else { self.size.1 }
	}

	/// 从标题栏那一侧露出 `extent` 这么长时看得见的范围。
	pub const fn reveal(&self, extent: i32) -> Rect {
		reveal(Rect::new(0, 0, self.size.0, self.size.1), self.style.edge, extent)
	}

	/// 标题栏连同它外面那条边框。`bare` 时也给出它浮出来的位置。
	pub const fn bar(&self) -> Rect {
		self.reveal(self.metrics.title + self.metrics.border)
	}

	/// 标题栏里放标题和标签的一条，沿着标题栏从 `start` 到 `end`，中间让开边框。
	fn along(&self, start: i32, end: i32) -> Rect {
		let bar = self.bar();
		if self.vertical() { Rect { top: start, bottom: end, ..bar } } else { Rect { left: start, right: end, ..bar } }
	}

	/// 标题栏有多长。
	const fn length(&self) -> i32 {
		if self.vertical() { self.size.1 } else { self.size.0 }
	}

	/// 标题栏右端（竖放时是下端）的按钮，从外往里排，最后是标题前面的返回。
	pub fn buttons(&self) -> Vec<(Button, Rect)> {
		let (width, step) = (self.px(24.0), self.px(26.0));
		let mut end = self.length() - self.metrics.border - self.px(4.0);
		let kinds = [Some(Button::Menu), Some(Button::Roll), self.style.filter.then_some(Button::Filter)];
		kinds
			.into_iter()
			.flatten()
			.map(|kind| {
				let area = (kind, self.along(end - width, end));
				end -= step;
				area
			})
			.chain(self.style.back.then(|| {
				let start = self.metrics.border + self.px(4.0);
				(Button::Back, self.along(start, start + width))
			}))
			.collect()
	}

	/// 标题栏里的内容从哪里开始排。
	fn start(&self) -> i32 {
		self.metrics.border + self.px(if self.style.back { 32.0 } else { 10.0 })
	}

	/// 按钮占掉的长度，不管显示没显示。
	fn buttons_length(&self) -> i32 {
		self.px(26.0) * if self.style.filter { 3 } else { 2 }
	}

	/// 按钮看得见的底色范围。
	pub fn button_face(&self, area: Rect) -> Rect {
		let inset = (self.metrics.title - self.px(22.0)) / 2;
		let inner = self.bar_inner();
		if self.vertical() {
			Rect { left: inner.left + inset, right: inner.right - inset, ..area }
		} else {
			Rect { top: inner.top + inset, bottom: inner.bottom - inset, ..area }
		}
	}

	/// 标题栏去掉外面的边框，文字按它居中。
	pub const fn bar_inner(&self) -> Rect {
		let (bar, border) = (self.bar(), self.metrics.border);
		match self.style.edge {
			RollEdge::Top => Rect { top: border, ..bar },
			RollEdge::Bottom => Rect { bottom: bar.bottom - border, ..bar },
			RollEdge::Left => Rect { left: border, ..bar },
			RollEdge::Right => Rect { right: bar.right - border, ..bar },
		}
	}

	/// 单个标题能用的范围，`before` 是前面的小图标占掉的长度。按钮藏着时标题可以铺到头。
	pub fn title_room(&self, before: i32, buttons: bool) -> Rect {
		let start = self.start() + before;
		let end = self.length() - self.metrics.border - self.px(4.0) - if buttons { self.buttons_length() } else { 0 };
		let inner = self.bar_inner();
		if self.vertical() { Rect { top: start, bottom: end.max(start), ..inner } } else { Rect { left: start, right: end.max(start), ..inner } }
	}

	/// 改名和筛选的输入框，占着标题或者标签的位置。竖放时是同样长的一条。
	pub fn field(&self, before: i32) -> Rect {
		let (room, height) = (self.title_room(before, true), self.px(22.0));
		if self.vertical() {
			Rect { top: room.top - self.px(4.0), ..Rect::new((room.left + room.right - height) / 2, room.top, height, room.height()) }
		} else {
			Rect { left: room.left - self.px(4.0), ..Rect::new(room.left, (room.top + room.bottom - height) / 2, room.width(), height) }
		}
	}

	/// 标签条从哪里到哪里。
	fn tabs_room(&self) -> (i32, i32) {
		let gap = self.px(4.0);
		(self.start() - self.px(6.0), self.length() - self.metrics.border - gap - self.buttons_length() - gap)
	}

	/// 标签占满了整条，两头没有空着的地方。
	pub fn tabs_shared(&self, strips: &[Rect]) -> bool {
		let ends = strips.first().zip(strips.last()).map(|(a, b)| if self.vertical() { (a.top, b.bottom) } else { (a.left, b.right) });
		ends == Some(self.tabs_room())
	}

	/// 各个标签接收鼠标的范围，高度是整个标题栏。`wanted` 是每个标签自己需要的长度，含标签后面的空隙。
	pub fn tabs(&self, wanted: &[i32]) -> Vec<Rect> {
		let (start, end) = self.tabs_room();
		let (room, count) = ((end - start).max(0), wanted.len().max(1) as i32);
		let total: i32 = wanted.iter().sum();
		if self.style.fill || total > room {
			let edge = |i: usize| start + (2 * room * i as i32 + count) / (2 * count);
			return (0..wanted.len()).map(|i| self.along(edge(i), edge(i + 1))).collect();
		}
		let mut at = if self.style.right { end - total } else { start };
		wanted
			.iter()
			.map(|&length| {
				at += length;
				self.along(at - length, at)
			})
			.collect()
	}

	/// 标签看得见的部分。
	pub fn tab_face(&self, tab: Rect) -> Rect {
		let inner = self.bar_inner();
		let (gap, across) = (self.px(4.0), self.px(if self.vertical() { 3.0 } else { 4.0 }));
		if self.vertical() {
			Rect { left: inner.left + across, right: inner.right - across, top: tab.top, bottom: tab.bottom - gap }
		} else {
			Rect { top: inner.top + across, bottom: inner.bottom - across, left: tab.left, right: tab.right - gap }
		}
	}

	/// 标题栏上这一点是第几个标签，两头的空隙算旁边的标签。
	pub fn tab_at(&self, tabs: &[Rect], point: Point) -> usize {
		let before = |r: &Rect| if self.vertical() { point.y < r.bottom } else { point.x < r.right };
		tabs.iter().position(before).unwrap_or(tabs.len().saturating_sub(1))
	}

	/// 标题栏以外的内容区。
	pub const fn body(&self) -> Rect {
		let (b, (width, height)) = (self.metrics.border, self.size);
		let inner = Rect { left: b, top: b, right: width - b, bottom: height - b };
		if self.style.bare {
			return inner;
		}
		let title = self.metrics.title;
		match self.style.edge {
			RollEdge::Top => Rect { top: inner.top + title, ..inner },
			RollEdge::Bottom => Rect { bottom: inner.bottom - title, ..inner },
			RollEdge::Left => Rect { left: inner.left + title, ..inner },
			RollEdge::Right => Rect { right: inner.right - title, ..inner },
		}
	}

	/// 详细信息视图的表头。
	pub fn header(&self) -> Option<Rect> {
		let body = self.body();
		matches!(self.style.view, FenceView::Details).then(|| {
			let left = body.left + self.px(4.0);
			Rect::new(left, body.top + self.px(2.0), body.right - self.px(4.0) - left, self.header_height())
		})
	}

	fn header_height(&self) -> i32 {
		round(f64::from(self.metrics.border + self.metrics.line) + 7.0 * self.scale())
	}

	/// 放图标的区域，不含表头，含四周的空白。
	pub fn list(&self) -> Rect {
		let body = self.body();
		Rect { top: self.header().map_or(body.top, |h| h.bottom + self.px(4.0) - self.px(2.0)), ..body }
	}

	/// 图标画在这个范围里，超出的裁掉。
	pub fn view(&self) -> Rect {
		self.list().inflate(-self.px(4.0))
	}

	/// 取多大的图标，像素。图标视图里画出来的可能更小，见 `content`。
	pub fn icon(&self) -> i32 {
		self.px(if self.style.view == FenceView::Icons { self.style.source as f32 } else { 20.0 })
	}

	/// 图标视图里一格的内容本来有多宽，DIP。
	fn full_content(&self) -> f64 {
		self.style.icons.content_width(self.style.names, f64::from(self.style.font))
	}

	/// 图标视图里名称有多宽、图标画多大。分区窄得一列都放不下时先收窄名称和留白，再缩小图标。
	fn content(&self) -> (i32, i32) {
		let scale = self.scale();
		let side = f64::from(2 * self.metrics.border) + (3.0 * scale).ceil();
		let room = (f64::from(self.view().width()) - 2.0 * side) / scale;
		let width = self.full_content().min(room.max(1.0));
		(round(width * scale), round(width.min(f64::from(self.style.icons.size)) * scale))
	}

	/// 图标视图里名称的宽度，不显示名称时只比图标宽一点。
	pub fn name_width(&self) -> i32 {
		self.content().0
	}

	/// 图标视图里图标上面、名称下面、图标和名称之间留多高。
	fn gaps(&self) -> [f64; 3] {
		self.style.icons.gaps(self.style.names).map(|dip| dip * self.scale())
	}

	/// 一格四周的外边距，两侧合计。
	fn margin(&self) -> i32 {
		self.px(2.0)
	}

	/// 内容宽 `content` 时一格有多宽。
	fn width_around(&self, content: i32) -> i32 {
		round(f64::from(content + 2 * self.metrics.border) + 6.0 * self.scale()) + self.margin()
	}

	/// 图标视图一格有多宽。
	fn cell_width(&self) -> i32 {
		self.width_around(self.content().0)
	}

	/// 图标视图里图标画成 `picture` 大、名称有 `lines` 行时一格有多高。
	fn height_around(&self, picture: i32, lines: u32) -> i32 {
		let [above, below, between] = self.gaps();
		let text = if self.style.names { lines.clamp(1, 2) as i32 * self.metrics.line } else { 0 };
		round(f64::from(picture + round(between) + text + 2 * self.metrics.border) + above + below) + self.margin()
	}

	fn cell_height(&self, lines: u32) -> i32 {
		self.height_around(self.content().1, lines)
	}

	/// 列表里一行的内容有多高。
	fn row_content(&self) -> i32 {
		// 详细信息视图里另外几列的文字总是离顶端 2。
		let drop = if self.style.view == FenceView::Details { self.metrics.drop.max(self.px(2.0)) } else { self.metrics.drop };
		self.px(20.0).max(drop + self.metrics.line)
	}

	/// 列表里一行有多高。
	fn row_height(&self) -> i32 {
		round(f64::from(2 * self.metrics.border + self.row_content()) + 6.0 * self.scale()) + self.metrics.border
	}

	/// 列表视图排成几列，每列至少 200 DIP。
	pub fn list_columns(&self) -> usize {
		match self.style.view {
			FenceView::List => (self.view().width() / self.px(200.0)).max(1) as usize,
			FenceView::Icons | FenceView::Details => 1,
		}
	}

	/// 全部内容高 `height` 时一行有多宽。详细信息视图给滚动条留出位置，免得它压住右对齐的大小。
	pub fn row_width(&self, height: i32) -> i32 {
		let view = self.view();
		view.width() - if self.style.view == FenceView::Details && height > view.height() { self.px(10.0) } else { 0 }
	}

	/// 图标视图一行排几个。
	pub fn icon_columns(&self) -> usize {
		(self.view().width() / self.cell_width()).max(1) as usize
	}

	/// 自由摆放时格子的大小。
	pub fn free_cell(&self, lines: impl IntoIterator<Item = u32>) -> (i32, i32) {
		(self.cell_width(), self.cell_height(lines.into_iter().max().unwrap_or(1)))
	}

	/// 排好全部图标。`lines` 是每个图标的名称有几行，`free` 是自由摆放时各自记下的列和行。
	pub fn flow(&self, lines: &[u32], free: &[Option<(i32, i32)>]) -> Flow {
		let count = lines.len();
		let mut cells = Vec::with_capacity(count);
		if self.style.view != FenceView::Icons {
			let (columns, height) = (self.list_columns(), self.row_height());
			let rows = count.div_ceil(columns) as i32 * height;
			let width = self.row_width(rows);
			// 每列一样宽，位置各自取整，相邻两列之间可能差一个像素。
			let part = |i: usize| round(f64::from(width) * i as f64 / columns as f64);
			for i in 0..count {
				let (column, row) = (i % columns, (i / columns) as i32);
				cells.push(Rect::new(part(column), row * height, part(1), height));
			}
			return Flow { cells, height: rows, below: 0, free: None };
		}
		let columns = self.icon_columns();
		if self.style.free {
			let (w, h) = self.free_cell(lines.iter().copied());
			let places = place_free(count, free, columns as i32);
			let rows = places.iter().map(|p| p.1 + 1).max().unwrap_or(0);
			cells.extend(places.iter().zip(lines).map(|(p, &l)| Rect::new(p.0 * w, p.1 * h, w, self.cell_height(l))));
			return Flow { cells, height: rows * h, below: 0, free: Some((w, h)) };
		}
		let mut top = 0;
		for row in lines.chunks(columns) {
			let height = self.cell_height(row.iter().copied().max().unwrap_or(1));
			cells.extend(row.iter().enumerate().map(|(i, &l)| Rect::new(i as i32 * self.cell_width(), top, self.cell_width(), self.cell_height(l))));
			top += height;
		}
		Flow { cells, height: top, below: 0, free: None }
	}

	/// 第 `index` 个图标滚动以后的格子。
	pub fn cell(&self, flow: &Flow, scroll: i32, index: usize) -> Rect {
		let view = self.view();
		flow.cells[index].offset(view.left, view.top - scroll)
	}

	/// 悬停和选中时有底色的范围。
	pub fn face(&self, cell: Rect) -> Rect {
		let one = self.metrics.border;
		if self.style.view != FenceView::Icons {
			// 详细信息视图给滚动条让出位置时只收窄内容，底色还是满宽。
			let right = if self.style.view == FenceView::Details { cell.left + self.view().width() } else { cell.right };
			return Rect { bottom: cell.bottom - one, right, ..cell };
		}
		let after = self.margin() - one;
		Rect { left: cell.left + one, top: cell.top + one, right: cell.right - after, bottom: cell.bottom - after }
	}

	/// 图标在格子里的位置。
	pub fn picture(&self, cell: Rect) -> Rect {
		let (face, one) = (self.face(cell), self.metrics.border);
		if self.style.view == FenceView::Icons {
			let (width, icon) = self.content();
			let left = face.left + one + self.px(3.0) + round(f64::from(width - icon) / 2.0);
			return Rect::new(left, face.top + one + round(self.gaps()[0]), icon, icon);
		}
		let icon = self.icon();
		Rect::new(face.left + one + self.px(4.0) + self.px(2.0), face.top + one + self.px(3.0), icon, icon)
	}

	/// 名称在格子里的位置。图标视图给出放得下两行的高度，详细信息视图只到名称列为止。
	pub fn name(&self, cell: Rect) -> Rect {
		let picture = self.picture(cell);
		if self.style.view == FenceView::Icons {
			let left = self.face(cell).left + self.metrics.border + self.px(3.0);
			return Rect::new(left, picture.bottom + round(self.gaps()[2]), self.name_width(), 2 * self.metrics.line + self.px(2.0));
		}
		let left = picture.right + self.px(8.0);
		let right = if self.style.view == FenceView::Details { cell.left + self.columns(cell.width())[0].1 } else { cell.right - self.metrics.border - self.px(4.0) };
		let top = picture.top + self.metrics.drop;
		Rect { left, top, right: right.max(left), bottom: top + self.metrics.line }
	}

	/// 展开以后完整名称的位置，一共 `lines` 行。
	pub fn open_name(&self, cell: Rect, lines: u32) -> Rect {
		let name = self.name(cell);
		Rect { bottom: name.bottom.max(name.top + lines as i32 * self.metrics.line + self.px(2.0)), ..name }
	}

	/// 展开完整名称以后有底色的范围，盖在下面的图标上。
	pub fn open_face(&self, cell: Rect, lines: u32) -> Rect {
		let (face, text) = (self.face(cell), self.name(cell).top + lines as i32 * self.metrics.line);
		let below = if self.style.view == FenceView::Icons { round(self.gaps()[1]) } else { self.px(3.0) };
		Rect { bottom: face.bottom.max(text + below + self.metrics.border), ..face }
	}

	/// 展开的名称下面还要留多少，和一格下面的外边距一样。
	pub fn open_end(&self, cell: Rect, lines: u32) -> i32 {
		self.open_face(cell, lines).bottom + (cell.bottom - self.face(cell).bottom)
	}

	/// 为了看见内容里的 `top` 到 `bottom`，从 `from` 滚到哪里最近。放不下时先看上面。
	pub fn scroll_to(&self, flow: &Flow, from: i32, (top, bottom): (i32, i32)) -> i32 {
		let view = self.view().height();
		let (above, under, large) = (top < from && bottom < from + view, bottom > from + view && top > from, bottom - top > view);
		let to = match (above, under, large) {
			(true, _, false) | (_, true, true) => top,
			(true, ..) | (_, true, _) => bottom - view,
			_ => from,
		};
		to.clamp(0, self.max_scroll(flow))
	}

	/// 详细信息视图四列的范围，相对一行的左边：名称、修改日期、类型、大小。名称至少留 120 DIP，放不下的从右往左不显示。
	pub fn columns(&self, width: i32) -> [Column; 4] {
		let edge = self.metrics.border + self.px(4.0);
		let mut rest = width - 2 * edge - self.px(150.0);
		let mut shown = [0; 3];
		for (shown, wanted) in shown.iter_mut().zip(self.style.columns) {
			let wanted = self.px(wanted);
			if rest < wanted {
				break;
			}
			*shown = wanted;
			rest -= wanted;
		}
		let end = width - edge;
		let size = end - shown[2];
		let kind = size - shown[1];
		let date = kind - shown[0];
		[(edge, date), (date, kind), (kind, size), (size, end)]
	}

	/// 名称列留够 120 DIP 以后，还能分给后三列多少，DIP。
	pub fn columns_room(&self, width: i32) -> f32 {
		(width - 2 * (self.metrics.border + self.px(4.0)) - self.px(150.0)) as f32 / self.metrics.scale
	}

	/// 表头上这一点是哪一列，或者哪条分隔线。
	pub fn header_at(&self, flow: &Flow, point: Point) -> Option<Spot> {
		let header = self.header().filter(|h| h.contains(point))?;
		let (x, columns) = (point.x - header.left, self.columns(self.row_width(flow.height)));
		let shown = |i: &usize| columns[*i].1 > columns[*i].0;
		let divider = (1..4).filter(shown).find(|&i| (x - columns[i].0).abs() <= self.px(4.0));
		divider.map(Spot::Divider).or_else(|| (0..4).filter(shown).find(|&i| (columns[i].0..columns[i].1).contains(&x)).map(Spot::Column))
	}

	/// 最多能往下滚多少。放得下时是 0。
	pub fn max_scroll(&self, flow: &Flow) -> i32 {
		(flow.extent() - self.view().height()).max(0)
	}

	/// 滚动条占的一条。放得下时没有。
	pub fn track(&self, flow: &Flow) -> Option<Rect> {
		let (list, width) = (self.list(), self.px(5.0));
		(self.max_scroll(flow) > 0).then(|| Rect::new(list.right - 2 * width, list.top + self.px(2.0), width, list.height() - 2 * self.px(2.0)))
	}

	/// 滚动条滑块。放得下时没有。
	pub fn thumb(&self, flow: &Flow, scroll: i32) -> Option<Rect> {
		let (track, most) = (self.track(flow)?, self.max_scroll(flow));
		let height = (track.height() * self.view().height() / flow.extent()).max(self.px(16.0)).min(track.height());
		let at = track.top + ((i64::from(track.height() - height) * i64::from(scroll.clamp(0, most))) / i64::from(most)) as i32;
		Some(Rect::new(track.left, at, track.width(), height))
	}

	/// 自动隐藏时画的细线，两个物理像素，贴在收向的那一侧。
	pub fn line(&self) -> Rect {
		reveal(Rect::new(0, 0, self.size.0, self.size.1), self.style.edge, 2)
	}

	/// 滚轮一格滚多少：图标视图是一行，列表是三行。
	pub fn wheel_step(&self, flow: &Flow) -> i32 {
		let row = flow.cells.first().map_or(0, |c| c.height());
		if self.style.view == FenceView::Icons { row } else { 3 * row }
	}

	/// 滑块挪了 `delta` 像素相当于滚动多少。
	pub fn thumb_step(&self, flow: &Flow, delta: i32) -> i32 {
		let (Some(track), Some(thumb)) = (self.track(flow), self.thumb(flow, 0)) else {
			return 0;
		};
		let room = track.height() - thumb.height();
		if room <= 0 { 0 } else { (i64::from(delta) * i64::from(self.max_scroll(flow)) / i64::from(room)) as i32 }
	}

	/// 滚动以后这一点落在第几个图标上。
	pub fn item_at(&self, flow: &Flow, scroll: i32, point: Point) -> Option<usize> {
		let view = self.view();
		if !view.contains(point) {
			return None;
		}
		let point = Point { x: point.x - view.left, y: point.y - view.top + scroll };
		flow.cells.iter().position(|&cell| self.face(cell).contains(point))
	}

	/// 拖着图标停在这个位置时，松手插到第几个前面，以及插入标记画在哪里。
	pub fn insert_at(&self, flow: &Flow, scroll: i32, point: Point) -> (usize, Option<Rect>) {
		let thick = self.px(3.0).max(1);
		let rows = self.style.view != FenceView::Icons && self.list_columns() == 1;
		let column = |x: i32, cell: Rect| Rect::new(x - thick / 2, cell.top, thick, cell.height());
		let row = |y: i32, cell: Rect| Rect::new(cell.left, y - thick / 2, cell.width(), thick);
		let mut previous: Option<Rect> = None;
		for index in 0..flow.cells.len() {
			let cell = self.cell(flow, scroll, index);
			if rows {
				if point.y < (cell.top + cell.bottom) / 2 {
					return (index, Some(row(cell.top, cell)));
				}
			} else if point.y < cell.top {
				// 在上一行后面的空白处，标记画在上一行末尾。
				let marker = previous.filter(|p| point.y >= p.top).map_or_else(|| column(cell.left, cell), |p| column(p.right, p));
				return (index, Some(marker));
			} else if point.y <= cell.bottom && point.x < (cell.left + cell.right) / 2 {
				return (index, Some(column(cell.left, cell)));
			}
			previous = Some(cell);
		}
		(flow.cells.len(), previous.map(|p| if rows { row(p.bottom, p) } else { column(p.right, p) }))
	}

	/// 自由摆放时这一点是哪一格，以及那一格的范围。
	pub fn free_at(&self, cell: (i32, i32), scroll: i32, point: Point) -> ((i32, i32), Rect) {
		let view = self.view();
		let column = (point.x - view.left).div_euclid(cell.0).clamp(0, self.icon_columns() as i32 - 1);
		let row = (point.y - view.top + scroll).div_euclid(cell.1).max(0);
		((column, row), Rect::new(view.left + column * cell.0, view.top + row * cell.1 - scroll, cell.0, cell.1).inflate(-self.metrics.border))
	}

	/// 刚好装下整数列、整数行图标时分区的宽和高，最多到工作区那么大。
	pub fn grid_sizes(&self, flow: &Flow, work: (i32, i32)) -> (Vec<i32>, Vec<i32>) {
		if flow.cells.is_empty() {
			return (Vec::new(), Vec::new());
		}
		let view = self.view();
		let chrome = (self.size.0 - view.width(), self.size.1 - view.height());
		// 分区窄得只有一列时格子是收窄过的，按没收窄的算，免得每个宽度都像刚好放得下。
		let width = self.width_around(round(self.full_content() * self.scale()));
		let widths = || (1..).map(|n| chrome.0 + n * width).take_while(|&w| w <= work.0).collect();
		if let Some((_, height)) = flow.free {
			// 第一行可能空着，每一行都一样高。
			return (widths(), (1..).map(|n| chrome.1 + n * height).take_while(|&h| h <= work.1).collect());
		}
		let mut bottoms: Vec<(i32, i32)> = Vec::new();
		for cell in &flow.cells {
			match bottoms.last_mut().filter(|b| b.0 == cell.top) {
				Some(row) => row.1 = row.1.max(cell.bottom),
				None => bottoms.push((cell.top, cell.bottom)),
			}
		}
		let first = bottoms[0].1;
		let mut heights: Vec<i32> = bottoms.iter().map(|b| b.1).collect();
		let mut next = heights[heights.len() - 1] + first;
		while chrome.1 + next <= work.1 {
			heights.push(next);
			next += first;
		}
		let widths = if self.style.view == FenceView::Icons { widths() } else { Vec::new() };
		(widths, heights.into_iter().map(|h| h + chrome.1).collect())
	}

	/// 这一点是不是在能拖着调整大小的边上，`shown` 是现在看得见的范围，`screen` 是显示器的范围，都是和 `point` 一样的坐标。
	pub fn grip(&self, shown: Rect, collapsed: bool, scrolling: bool, screen: Rect, point: Point) -> Sides {
		if !shown.contains(point) {
			return Sides::default();
		}
		let border = (5.0 * self.metrics.scale).ceil() as i32;
		// 收起以后只能顺着那一条的长边调整。
		let (across, along) = (!(collapsed && self.vertical()), !(collapsed && !self.vertical()));
		let mut sides = Sides {
			left: across && point.x < shown.left + border,
			right: across && point.x >= shown.right - border,
			top: along && point.y < shown.top + border,
			bottom: along && point.y >= shown.bottom - border,
		};
		let mut corner = !collapsed;
		// 标题栏贴着屏幕边缘时，鼠标顶到边上要点得到标签，那条边不当作调整大小的边。
		match self.style.edge {
			RollEdge::Top => sides.top &= shown.top > screen.top,
			RollEdge::Left => sides.left &= shown.left > screen.left,
			RollEdge::Bottom => {
				corner &= shown.bottom < screen.bottom;
				sides.bottom &= shown.bottom < screen.bottom;
			}
			RollEdge::Right => {
				corner &= shown.right < screen.right;
				sides.right &= shown.right < screen.right;
			}
		}
		if corner && !sides.left && !sides.top && self.in_corner(shown, scrolling, point) {
			return Sides { right: true, bottom: true, ..Sides::default() };
		}
		if sides.top || sides.left {
			(sides.bottom, sides.right) = (sides.bottom && !sides.top, sides.right && !sides.left);
		}
		sides
	}

	/// 右下角比别处好抓：沿着两条边和圆弧往里多算一些，让开滚动条。
	fn in_corner(&self, shown: Rect, scrolling: bool, point: Point) -> bool {
		let scale = self.metrics.scale;
		let (dx, dy) = ((shown.right - point.x) as f32, (shown.bottom - point.y) as f32);
		let least = shown.width().min(shown.height()) as f32;
		let radius = self.metrics.radius.min(least * 0.5);
		let border = (5.0 * scale).ceil();
		let reach = (least * 0.4).min((17.0 * scale).max(radius * 0.55 + border));
		if dx > reach || dy > reach {
			return false;
		}
		if dx <= border || dy <= border {
			return true;
		}
		if scrolling && dx <= (10.0 * scale).ceil() {
			return false;
		}
		let (a, b) = ((radius - dx).max(0.0), (radius - dy).max(0.0));
		let inner = (radius - border - 2.0 * scale).max(0.0);
		dx + dy <= 17.0 * scale || a * a + b * b > inner * inner
	}
}

/// `bounds` 从 `edge` 那一侧露出 `extent` 这么长的范围。
pub const fn reveal(bounds: Rect, edge: RollEdge, extent: i32) -> Rect {
	match edge {
		RollEdge::Top => Rect { bottom: bounds.top + extent, ..bounds },
		RollEdge::Bottom => Rect { top: bounds.bottom - extent, ..bounds },
		RollEdge::Left => Rect { right: bounds.left + extent, ..bounds },
		RollEdge::Right => Rect { left: bounds.right - extent, ..bounds },
	}
}

/// 拖着第 `divider` 列左边的分隔线挪了 `dx`，后三列各变成多宽，单位都是 DIP。`room` 是后三列一共能占多宽。
///
/// 两边的列此消彼长。左边是名称列时只改右边那一列，名称列要留够。
pub fn drag_divider(widths: [f32; 3], divider: usize, dx: f32, room: f32) -> [f32; 3] {
	/// 一列最窄多少。
	const LEAST: f32 = 40.0;
	let (mut widths, right) = (widths, divider - 1);
	let least = if right == 0 { widths.iter().sum::<f32>() - room } else { LEAST - widths[right - 1] };
	// 自动宽度可能比最窄的还窄，上下限会颠倒，不能用 clamp。
	let dx = dx.max(least).min(widths[right] - LEAST);
	if right > 0 {
		widths[right - 1] += dx;
	}
	widths[right] -= dx;
	widths
}

/// 把分区排成网格，每行最多三个，整体从工作区左上角开始。每个放得下 `columns` 列 `rows` 行图标。
pub fn arrange(work: Rect, metrics: &Metrics, count: usize, columns: i32, rows: i32) -> Vec<Rect> {
	let frame = Frame { size: (0, 0), style: Style::default(), metrics: *metrics };
	let view = frame.view();
	let (wide, picture) = (round(frame.full_content() * frame.scale()), frame.icon());
	let (width, height) = (columns * frame.width_around(wide) - view.width(), rows * frame.height_around(picture, 1) - view.height());
	let gap = (24.0 * metrics.scale) as i32;
	let per_row = ((work.width() - gap) / (width + gap)).clamp(1, 3) as usize;
	(0..count)
		.map(|i| Rect::new(work.left + gap + (i % per_row) as i32 * (width + gap), work.top + gap + (i / per_row) as i32 * (height + gap), width, height))
		.collect()
}

/// 一个分区现在在屏幕上的样子。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Shape {
	/// 展开时的屏幕范围。
	pub bounds: Rect,
	/// 看得见的部分。
	pub visible: Rect,
	pub frame: Frame,
	pub collapsed: bool,
	pub locked: bool,
	/// 内容放不下，有滚动条。
	pub scrolls: bool,
}

impl Shape {
	pub const fn local(&self, point: Point) -> Point {
		Point { x: point.x - self.bounds.left, y: point.y - self.bounds.top }
	}

	/// 标题栏现在有没有显示。
	const fn titled(&self) -> bool {
		self.collapsed || !self.frame.style.bare
	}
}

/// 鼠标落在哪里。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Hit {
	Title(usize),
	Button(usize, Button),
	Body(usize),
	/// 能拖着调整大小的边。
	Edge(usize, Sides),
	Desktop,
}

impl Hit {
	pub const fn fence(self) -> Option<usize> {
		match self {
			Self::Title(fence) | Self::Button(fence, _) | Self::Body(fence) | Self::Edge(fence, _) => Some(fence),
			Self::Desktop => None,
		}
	}
}

/// 从最上层往下找第一个包含该点的分区。`order` 从下到上排列，`screen` 是显示器的范围。
pub fn hit_test(order: &[usize], shapes: &[Shape], screen: Rect, point: Point) -> Hit {
	let Some(&index) = order.iter().rev().find(|&&i| shapes[i].visible.contains(point)) else {
		return Hit::Desktop;
	};
	let s = &shapes[index];
	let sides = if s.locked { Sides::default() } else { s.frame.grip(s.visible, s.collapsed, s.scrolls, screen, point) };
	if sides.any() {
		return Hit::Edge(index, sides);
	}
	let local = s.local(point);
	if !s.titled() || !s.frame.bar().contains(local) {
		return Hit::Body(index);
	}
	s.frame.buttons().iter().find(|b| b.1.contains(local)).map_or(Hit::Title(index), |b| Hit::Button(index, b.0))
}

/// 拖着分区 `dragged` 时松手会合并到哪个分区：除它以外最上面的那个，没有锁定，并且鼠标在标题栏上。
pub fn merge_target(order: &[usize], shapes: &[Shape], point: Point, dragged: usize) -> Option<usize> {
	let under = order.iter().rev().copied().find(|&i| i != dragged && shapes[i].visible.contains(point))?;
	let s = &shapes[under];
	(!s.locked && s.frame.bar().contains(s.local(point))).then_some(under)
}

/// 自由摆放时各个图标放在第几列第几行。没记过的、和别人撞在一格的、现在放不下的，都接在最后面依次排。
fn place_free(count: usize, wanted: &[Option<(i32, i32)>], columns: i32) -> Vec<(i32, i32)> {
	let mut used = std::collections::HashSet::new();
	let mut places: Vec<Option<(i32, i32)>> = (0..count)
		.map(|i| wanted.get(i).copied().flatten().filter(|&(column, row)| (0..columns).contains(&column) && row >= 0 && used.insert((column, row))))
		.collect();
	let next = used.iter().map(|&(column, row)| row * columns + column).max().unwrap_or(-1) + 1;
	for (at, place) in (next..).zip(places.iter_mut().filter(|p| p.is_none())) {
		*place = Some((at % columns, at / columns));
	}
	places.into_iter().flatten().collect()
}

#[cfg(test)]
mod tests {
	use super::*;

	fn frame(size: (i32, i32), style: Style) -> Frame {
		Frame { size, style, metrics: Metrics::new(1.5) }
	}

	fn shape(bounds: Rect, style: Style) -> Shape {
		let frame = Frame { size: (bounds.width(), bounds.height()), style, metrics: Metrics::new(1.0) };
		Shape { bounds, visible: bounds, frame, collapsed: false, locked: false, scrolls: false }
	}

	const SCREEN: Rect = Rect::new(0, 0, 1000, 1000);

	#[test]
	fn hit_prefers_topmost() {
		let shapes = [shape(Rect::new(0, 0, 300, 200), Style::default()), shape(Rect::new(100, 0, 300, 200), Style::default())];
		let at = |order: [usize; 2], x: i32, y: i32| hit_test(&order, &shapes, SCREEN, Point { x, y });
		assert_eq!(at([0, 1], 150, 10), Hit::Title(1));
		assert_eq!(at([1, 0], 150, 10), Hit::Title(0));
		assert_eq!(at([0, 1], 150, 100), Hit::Body(1));
		assert_eq!(at([0, 1], 385, 10), Hit::Button(1, Button::Menu));
		assert_eq!(at([0, 1], 355, 10), Hit::Button(1, Button::Roll));
		assert_eq!(at([0, 1], 399, 100), Hit::Edge(1, Sides { right: true, ..Default::default() }));
		assert_eq!(at([0, 1], 400, 10), Hit::Desktop);
	}

	#[test]
	fn hit_ignores_rolled_up_area() {
		let whole = shape(Rect::new(0, 100, 300, 200), Style { edge: RollEdge::Bottom, bare: true, ..Default::default() });
		let rolled = Shape { visible: whole.frame.reveal(32).offset(0, 100), collapsed: true, ..whole };
		let at = |s: Shape, y: i32| hit_test(&[0], &[s], SCREEN, Point { x: 50, y });
		assert_eq!((at(rolled, 285), at(rolled, 267)), (Hit::Title(0), Hit::Desktop));
		// 展开以后没有标题栏。
		assert_eq!(at(whole, 285), Hit::Body(0));
		let locked = Shape { locked: true, ..whole };
		assert_eq!((at(whole, 101), at(locked, 101)), (Hit::Edge(0, Sides { top: true, ..Default::default() }), Hit::Body(0)));
	}

	#[test]
	fn merge_needs_the_topmost_title_bar() {
		let shape = |x: i32, y: i32| shape(Rect::new(x, y, 200, 200), Style::default());
		// 1 压在 0 上面，2 正被拖着。
		let shapes = [shape(0, 0), shape(100, 10), shape(0, 0)];
		let order = [0, 1, 2];
		let at = |shapes: &[Shape], x: i32, y: i32| merge_target(&order, shapes, Point { x, y }, 2);
		assert_eq!(at(&shapes, 50, 5), Some(0));
		assert_eq!(at(&shapes, 150, 15), Some(1));
		// 0 的标题栏在这里被 1 的内容区压住。
		assert_eq!(at(&[shapes[0], shape(100, -50), shapes[2]], 150, 5), None);
		assert_eq!(at(&shapes, 50, 100), None);
		assert_eq!(at(&[Shape { locked: true, ..shapes[0] }, shapes[1], shapes[2]], 50, 5), None);
	}

	#[test]
	fn arranged_fences_stay_inside_and_apart() {
		let work = Rect::new(0, 0, 3840, 2088);
		let fences = arrange(work, &Metrics::new(1.5), 6, 4, 3);
		for (i, a) in fences.iter().enumerate() {
			assert_eq!(a.intersect(work), Some(*a));
			assert!(fences[i + 1..].iter().all(|b| a.intersect(*b).is_none()));
		}
		let f = frame((fences[0].width(), fences[0].height()), Style::default());
		assert_eq!(f.icon_columns(), 4);
		assert_eq!(f.max_scroll(&f.flow(&[1; 12], &[])), 0);
		assert!(f.max_scroll(&f.flow(&[1; 13], &[])) > 0);
	}

	#[test]
	fn title_bar_on_every_side() {
		let on = |edge| frame((400, 300), Style { edge, ..Default::default() });
		assert_eq!(on(RollEdge::Top).strip(), 49);
		assert_eq!(on(RollEdge::Top).body(), Rect { left: 2, top: 47, right: 398, bottom: 298 });
		assert_eq!(on(RollEdge::Bottom).body(), Rect { left: 2, top: 2, right: 398, bottom: 253 });
		assert_eq!(on(RollEdge::Left).body(), Rect { left: 47, top: 2, right: 398, bottom: 298 });
		assert_eq!(on(RollEdge::Right).body(), Rect { left: 2, top: 2, right: 353, bottom: 298 });
		assert_eq!(on(RollEdge::Bottom).reveal(49), Rect { left: 0, top: 251, right: 400, bottom: 300 });
		assert_eq!(on(RollEdge::Right).extent(), 400);
		for edge in [RollEdge::Top, RollEdge::Bottom, RollEdge::Left, RollEdge::Right] {
			let f = on(edge);
			assert!(f.body().intersect(f.bar()).is_none(), "{edge:?}");
			assert!(f.buttons().iter().all(|b| f.bar().encloses(b.1)), "{edge:?}");
		}
		let bare = frame((400, 300), Style { bare: true, ..Default::default() });
		assert_eq!(bare.body(), Rect { left: 2, top: 2, right: 398, bottom: 298 });
	}

	#[test]
	fn tabs_share_or_fit() {
		let filled = frame((600, 300), Style::default());
		let tabs = filled.tabs(&[10, 10, 10]);
		assert_eq!((tabs[0].left, tabs[0].top, tabs[0].bottom), (8, 0, 47));
		assert_eq!((tabs[0].right, tabs[1].right), (tabs[1].left, tabs[2].left));
		assert!(tabs[2].right < filled.buttons()[1].1.left);
		let fitted = frame((600, 300), Style { fill: false, ..Default::default() });
		assert_eq!(fitted.tabs(&[100, 50])[1], Rect { left: 108, top: 0, right: 158, bottom: 47 });
		let right = frame((600, 300), Style { fill: false, right: true, ..Default::default() });
		assert_eq!(right.tabs(&[100, 50])[1].right, tabs[2].right);
		// 放不下就平分。
		assert_eq!(fitted.tabs(&[900, 50])[0].width(), fitted.tabs(&[900, 50])[1].width());
		let upright = frame((300, 600), Style { edge: RollEdge::Left, ..Default::default() });
		let tabs = upright.tabs(&[10, 10]);
		assert_eq!((tabs[0].left, tabs[0].right, tabs[0].top), (0, 47, 8));
		assert_eq!(upright.tab_at(&tabs, Point { x: 20, y: tabs[1].top }), 1);
		assert_eq!(upright.tab_at(&tabs, Point { x: 20, y: 599 }), 1);
	}

	#[test]
	fn rows_are_as_high_as_their_tallest_name() {
		let f = frame((700, 400), Style::default());
		assert_eq!(f.icon_columns(), 4);
		let flow = f.flow(&[1, 2, 1, 1, 1], &[]);
		let (one, two) = (flow.cells[0].height(), flow.cells[1].height());
		assert_eq!(two - one, f.metrics.line);
		assert_eq!(flow.cells[4].top, two);
		assert_eq!(flow.height, two + one);
		// 名称下面的空白不算图标。
		let view = f.view();
		assert_eq!(f.item_at(&flow, 0, Point { x: view.left + 20, y: view.top + one + 5 }), None);
		assert_eq!(f.item_at(&flow, 0, Point { x: view.left + 20, y: view.top + two + 5 }), Some(4));
		assert_eq!(f.item_at(&flow, 0, Point { x: view.left - 1, y: view.top + 5 }), None);
	}

	#[test]
	fn dividers_trade_width() {
		let widths = [140.0, 110.0, 80.0];
		assert_eq!(drag_divider(widths, 2, 20.0, 500.0), [160.0, 90.0, 80.0]);
		assert_eq!(drag_divider(widths, 2, 200.0, 500.0), [210.0, 40.0, 80.0]);
		assert_eq!(drag_divider(widths, 3, -200.0, 500.0), [140.0, 40.0, 150.0]);
		// 名称列让出来的有限。
		assert_eq!(drag_divider(widths, 1, -30.0, 500.0), [170.0, 110.0, 80.0]);
		assert_eq!(drag_divider(widths, 1, -300.0, 350.0), [160.0, 110.0, 80.0]);
	}

	#[test]
	fn header_finds_columns_and_dividers() {
		let details = frame((1200, 400), Style { view: FenceView::Details, ..Default::default() });
		let flow = details.flow(&[1; 3], &[]);
		let (header, columns) = (details.header().unwrap(), details.columns(details.row_width(flow.height)));
		let at = |x: i32| details.header_at(&flow, Point { x: header.left + x, y: header.top + 5 });
		assert_eq!([at(columns[0].0 + 20), at(columns[2].0 + 20)], [Some(Spot::Column(0)), Some(Spot::Column(2))]);
		assert_eq!([at(columns[1].0 - 3), at(columns[3].0 + 3)], [Some(Spot::Divider(1)), Some(Spot::Divider(3))]);
		assert_eq!(details.header_at(&flow, Point { x: 100, y: header.bottom + 5 }), None);
		// 要滚动时给滚动条让出位置。
		let long = details.flow(&[1; 40], &[]);
		assert_eq!(long.cells[0].width() + 15, flow.cells[0].width());
	}

	#[test]
	fn lists_split_into_columns() {
		let list = |width| frame((width, 400), Style { view: FenceView::List, ..Default::default() });
		assert_eq!((list(400).list_columns(), list(700).list_columns()), (1, 2));
		let flow = list(700).flow(&[1; 3], &[]);
		assert_eq!(flow.cells[2].left, 0);
		assert_eq!(flow.height, 2 * flow.cells[0].height());
		let details = frame((1200, 400), Style { view: FenceView::Details, ..Default::default() });
		let columns = details.columns(1000);
		assert_eq!(columns[3].1 - columns[3].0, 120);
		assert_eq!(columns[1].1 - columns[1].0, 210);
		// 窄了以后先去掉大小，再去掉类型。
		let narrow = details.columns(660);
		assert_eq!((narrow[3].1 - narrow[3].0, narrow[2].1 - narrow[2].0), (0, 165));
		assert!(details.header().is_some_and(|h| h.bottom < details.view().top));
	}

	#[test]
	fn long_names_can_be_scrolled_to() {
		let f = frame((300, 200), Style::default());
		let mut flow = f.flow(&[1; 3], &[]);
		let (last, most) = (flow.cells[2], f.max_scroll(&flow));
		flow.below = f.open_end(last, 6);
		assert!(f.max_scroll(&flow) > most);
		// 滚到底时最后一行名称露出来了。
		let face = f.open_face(f.cell(&flow, f.max_scroll(&flow), 2), 6);
		assert!(face.bottom <= f.view().bottom, "{face:?}");
		// 名称短时不变。
		flow.below = f.open_end(last, 1);
		assert_eq!(f.max_scroll(&flow), most);
	}

	#[test]
	fn scrolls_no_further_than_needed() {
		let f = frame((300, 200), Style::default());
		let (flow, view) = (f.flow(&[1; 40], &[]), f.view().height());
		assert_eq!([f.scroll_to(&flow, 100, (110, 130)), f.scroll_to(&flow, 100, (50, 80)), f.scroll_to(&flow, 0, (view, view + 20))], [100, 50, 20]);
		assert_eq!([f.scroll_to(&flow, 0, (view, 3 * view)), f.scroll_to(&flow, 5 * view, (0, 2 * view))], [view, view]);
	}

	#[test]
	fn free_cells_keep_their_gaps() {
		assert_eq!(place_free(4, &[Some((2, 0)), None, Some((2, 0)), Some((9, 0))], 3), [(2, 0), (0, 1), (1, 1), (2, 1)]);
		let f = frame((700, 400), Style { free: true, ..Default::default() });
		let size = f.free_cell([1]);
		assert_eq!(f.free_at(size, 0, Point { x: f.view().left + size.0 + 1, y: f.view().top + 1 }).0, (1, 0));
		assert_eq!(f.free_at(size, 0, Point { x: 9999, y: -50 }).0, (3, 0));
	}

	#[test]
	fn markers_between_icons() {
		let f = frame((500, 400), Style::default());
		let flow = f.flow(&[1; 4], &[]);
		let at = |x: i32, y: i32| f.insert_at(&flow, 0, Point { x: f.view().left + x, y: f.view().top + y });
		let (w, h) = (flow.cells[0].width(), flow.cells[0].height());
		assert_eq!(f.icon_columns(), 3);
		assert_eq!(at(w / 2 - 1, 5).0, 0);
		assert_eq!(at(w / 2 + 1, 5).0, 1);
		// 一行末尾后面的空白插到下一行最前面，标记画在这一行末尾。
		let (index, marker) = at(3 * w - 5, 5);
		assert_eq!((index, marker.map(|m| m.top)), (3, Some(f.view().top)));
		assert_eq!(at(3 * w, h + 5).0, 4);
		let list = frame((400, 400), Style { view: FenceView::List, ..Default::default() });
		let flow = list.flow(&[1; 2], &[]);
		let (index, marker) = list.insert_at(&flow, 0, Point { x: 100, y: list.view().top + flow.cells[0].height() });
		assert_eq!((index, marker.map(Rect::width)), (1, Some(flow.cells[0].width())));
	}

	#[test]
	fn scrolling_and_thumb() {
		let f = frame((400, 300), Style::default());
		let flow = f.flow(&[1; 40], &[]);
		let most = f.max_scroll(&flow);
		assert!(most > 0);
		let (top, bottom) = (f.thumb(&flow, 0).expect("放不下"), f.thumb(&flow, most).expect("放不下"));
		assert_eq!((top.top, bottom.bottom), (f.list().top + 3, f.list().bottom - 3));
		let whole = f.thumb_step(&flow, bottom.top - top.top);
		assert!((whole - most).abs() <= 1, "{whole} {most}");
		assert_eq!(f.thumb(&f.flow(&[1], &[]), 0), None);
	}

	#[test]
	fn grid_sizes_fit_exactly() {
		let f = frame((400, 300), Style::default());
		let flow = f.flow(&[1; 6], &[]);
		let (widths, heights) = f.grid_sizes(&flow, (1000, 1000));
		for (n, &width) in widths.iter().enumerate() {
			assert_eq!(Frame { size: (width, 300), ..f }.icon_columns(), n + 1);
			if n > 0 {
				assert_eq!(Frame { size: (width - 1, 300), ..f }.icon_columns(), n);
			}
		}
		let rows = flow.cells.last().expect("有六个").bottom;
		assert!(heights.iter().any(|&h| Frame { size: (400, h), ..f }.view().height() == rows));
		assert!(heights.iter().all(|&h| h <= 1000));
	}

	#[test]
	fn edges_can_be_dragged() {
		let screen = Rect::new(0, 0, 1000, 1000);
		let f = frame((400, 300), Style::default());
		let shown = Rect::new(100, 100, 400, 300);
		let at = |x: i32, y: i32| f.grip(shown, false, false, screen, Point { x, y });
		assert_eq!(at(101, 200), Sides { left: true, ..Default::default() });
		assert_eq!(at(101, 101), Sides { left: true, top: true, ..Default::default() });
		assert_eq!(at(499, 399), Sides { right: true, bottom: true, ..Default::default() });
		assert_eq!(at(490, 390), Sides { right: true, bottom: true, ..Default::default() });
		assert!(!at(300, 250).any());
		// 收起以后只能左右调整。
		let strip = f.reveal(f.strip()).offset(100, 100);
		assert!(!f.grip(strip, true, false, screen, Point { x: 300, y: 101 }).any());
		assert!(f.grip(strip, true, false, screen, Point { x: 101, y: 120 }).left);
		// 贴着屏幕上边时标题栏点得到最上面一行。
		let docked = Rect::new(100, 0, 400, 300);
		assert!(!f.grip(docked, false, false, screen, Point { x: 300, y: 0 }).any());
	}

	/// 从 WPF 版的分区里量到的几组：视口，第一个和最后一个的底色，最后一个的图标和名称。
	#[test]
	#[rustfmt::skip]
	fn matches_the_original_pixels() {
		type Sample<'a> = (f32, (i32, i32), RollEdge, FenceView, [i32; 3], bool, f32, i32, &'a [u32], [i32; 4], [[i32; 4]; 2], [i32; 4], [i32; 2]);
		let samples: [Sample; 8] = [
			(1.0, (809, 600), RollEdge::Left, FenceView::Icons, [92, 53, 207], true, 12.0, 17, &[1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1], [35, 5, 804, 595], [[36, 6, 159, 140], [36, 278, 159, 412]], [52, 289, 144, 381], [40, 385]),
			(1.5, (876, 209), RollEdge::Right, FenceView::Icons, [55, 42, 88], true, 12.0, 24, &[2, 1, 1, 2], [8, 8, 823, 201], [[10, 10, 133, 162], [388, 10, 511, 162]], [408, 19, 490, 101], [394, 107]),
			(2.0, (1342, 1132), RollEdge::Left, FenceView::Icons, [76, 194, 145], true, 12.0, 31, &[1, 2, 1, 1, 1, 1, 1, 1, 2], [70, 10, 1332, 1122], [[72, 12, 411, 233], [758, 493, 1097, 745]], [852, 509, 1004, 661], [766, 669]),
			(1.0, (647, 389), RollEdge::Left, FenceView::Icons, [39, 55, 46], false, 12.0, 17, &[1, 1, 1, 1, 1, 1, 1, 1, 1, 1], [35, 5, 642, 384], [[36, 6, 92, 53], [558, 6, 614, 53]], [566, 9, 605, 48], [0, 0]),
			(1.0, (506, 454), RollEdge::Right, FenceView::List, [25, 60, 266], true, 9.0, 14, &[1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1], [5, 5, 471, 449], [[5, 5, 238, 33], [5, 266, 238, 294]], [12, 270, 32, 290], [40, 274]),
			(1.5, (798, 401), RollEdge::Left, FenceView::List, [45, 79, 44], true, 16.0, 31, &[1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1], [53, 8, 790, 393], [[53, 8, 421, 52], [53, 376, 421, 420]], [64, 382, 94, 412], [106, 382]),
			(2.0, (1412, 750), RollEdge::Bottom, FenceView::Details, [50, 81, 272], true, 9.0, 24, &[1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1], [10, 58, 1402, 680], [[10, 58, 1402, 114], [10, 1044, 1402, 1100]], [24, 1052, 64, 1092], [80, 1060]),
			(1.5, (1038, 144), RollEdge::Top, FenceView::Details, [89, 197, 263], true, 16.0, 31, &[1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1], [8, 103, 1030, 136], [[8, 103, 1030, 150], [8, 740, 1030, 787]], [19, 746, 49, 776], [61, 746]),
		];
		for (scale, size, edge, view, [icon, wide, tall], names, font, line, lines, shown, faces, picture, name) in samples {
			let drop = (((20.0 - 1.27 * font) / 2.0).round_ties_even().max(0.0) * scale).round_ties_even() as i32;
			let style = Style { edge, view, names, font, icons: IconLayout { size: icon, wide, tall }, ..Default::default() };
			let frame = Frame { size, style, metrics: Metrics::new(scale).with_line((line, drop)) };
			let four = |r: Rect| [r.left, r.top, r.right, r.bottom];
			let flow = frame.flow(lines, &[]);
			let [first, last] = [0, lines.len() - 1].map(|i| frame.cell(&flow, 0, i));
			let text = frame.name(last);
			assert_eq!((four(frame.view()), [four(frame.face(first)), four(frame.face(last))], four(frame.picture(last))), (shown, faces, picture), "{scale} {view:?}");
			assert_eq!(if names { [text.left, text.top] } else { [0, 0] }, name, "{scale} {view:?}");
		}
	}
}
