//! 详细信息视图的表头和滚动条：拖动列宽、点表头排序、拖滑块。规则与 WPF 版 `Views/FenceWindow.xaml.cs` 一致。

use super::command::Change;
use super::*;
use crate::frame::drag_divider;
use crate::settings::{FenceSettings, SortField};

/// 表头上各列对应的排序方式。
const FIELDS: [SortField; 4] = [SortField::Name, SortField::Modified, SortField::Type, SortField::Size];

/// 排序方式在表头的第几列。自定义排序不属于哪一列。
pub(super) fn column_of(field: SortField) -> Option<usize> {
	FIELDS.iter().position(|&f| f == field)
}

/// 按住了表头或滚动条，记下按下时的样子，后面都从这里算。
pub(super) struct Grip {
	/// 哪个标签。
	pub(super) number: usize,
	spot: Spot,
	from: Point,
	scroll: i32,
	/// 后三列显示着多宽，一共能占多宽，DIP。
	widths: [f32; 3],
	room: f32,
}

/// 后三列的宽度设成这样，空的是自动。
fn set_width(own: &mut FenceSettings, column: usize, width: Option<f32>) {
	let slot = match column {
		1 => &mut own.details_date_width,
		2 => &mut own.details_type_width,
		_ => &mut own.details_size_width,
	};
	*slot = width.map(f64::from);
}

impl App {
	/// 这个位置是表头的哪一处，或者滚动条的滑块。
	pub(super) fn part_under(&self, screen: usize, fence: usize, point: Point) -> Option<Spot> {
		let s = &self.screens[screen];
		let f = &s.fences[fence];
		if f.tab().sealed {
			return None;
		}
		let (frame, point) = (s.frame(fence), f.shape(&s.metrics).local(point));
		let thumb = frame.thumb(&f.flow, f.tab().scroll).filter(|t| t.contains(point));
		thumb.map(|_| Spot::Thumb).or_else(|| frame.header_at(&f.flow, point))
	}

	/// 在表头或滚动条上按下。不是这些地方时返回假。
	pub(super) fn press_part(&mut self, window: HWND, screen: usize, fence: usize, point: Point) -> bool {
		let s = &self.screens[screen];
		let f = &s.fences[fence];
		let (frame, local) = (s.frame(fence), f.shape(&s.metrics).local(point));
		let Some(spot) = self.part_under(screen, fence, point) else {
			// 点滑块上面或下面翻一页。
			let (track, thumb) = (frame.track(&f.flow), frame.thumb(&f.flow, f.tab().scroll));
			let Some((_, thumb)) = track.filter(|t| t.contains(local)).zip(thumb) else {
				return false;
			};
			let page = frame.view().height();
			self.scroll_by(screen, fence, if local.y < thumb.top { -page } else { page });
			return true;
		};
		let width = frame.row_width(f.flow.height);
		let shown = frame.columns(width);
		let widths = std::array::from_fn(|i| (shown[i + 1].1 - shown[i + 1].0) as f32 / s.metrics.scale);
		self.grip = Some(Grip { number: f.tab().number, spot, from: point, scroll: f.tab().scroll, widths, room: frame.columns_room(width) });
		if !self.isolated {
			unsafe { SetCapture(window) };
		}
		self.show_grabbed(screen, fence, Some(spot).filter(|s| !matches!(s, Spot::Column(_))));
		true
	}

	fn show_grabbed(&mut self, screen: usize, fence: usize, spot: Option<Spot>) {
		let before = std::mem::replace(&mut self.screens[screen].fences[fence].grabbed, spot);
		for spot in [before, spot].into_iter().flatten() {
			let area = self.part_area(screen, fence, spot);
			self.refresh(screen, fence, Some(&[area]));
		}
	}

	/// 表头和滚动条的悬停变了要重画哪里。
	pub(super) fn part_area(&self, screen: usize, fence: usize, spot: Spot) -> Rect {
		let s = &self.screens[screen];
		let frame = s.frame(fence);
		if spot == Spot::Thumb {
			// 指着时变粗，左边多留一点。
			let track = frame.track(&s.fences[fence].flow).unwrap_or_default();
			return Rect { left: track.left - track.width(), ..track };
		}
		frame.header().unwrap_or_default().inflate(s.metrics.border)
	}

	/// 按着表头或滚动条的鼠标到了这里。
	pub(super) fn hold(&mut self, point: Point) {
		let Some(grip) = &self.grip else {
			return;
		};
		let Some((screen, fence, tab)) = self.find_tab(grip.number).filter(|&(s, f, t)| self.screens[s].fences[f].active == t) else {
			return;
		};
		let s = &mut self.screens[screen];
		match grip.spot {
			Spot::Thumb => {
				let frame = s.frame(fence);
				let f = &mut s.fences[fence];
				let to = (grip.scroll + frame.thumb_step(&f.flow, point.y - grip.from.y)).clamp(0, frame.max_scroll(&f.flow));
				f.scrolling = None;
				if std::mem::replace(&mut f.tab_mut().scroll, to) != to {
					let area = frame.list();
					self.refresh(screen, fence, Some(&[area]));
				}
			}
			Spot::Divider(divider) => {
				let dx = (point.x - grip.from.x) as f32 / s.metrics.scale;
				// 没动过的不能把自动宽度变成固定的。
				if point.x == grip.from.x && s.fences[fence].tabs[tab].style.columns == grip.widths {
					return;
				}
				let widths = drag_divider(grip.widths, divider, dx, grip.room);
				let number = grip.number;
				if self.columns_shown(screen, fence) != widths {
					self.set_widths(number, divider, |i| Some(widths[i - 1]));
				}
			}
			_ => {}
		}
	}

	fn columns_shown(&self, screen: usize, fence: usize) -> [f32; 3] {
		self.screens[screen].fences[fence].style().columns
	}

	/// 改分隔线两侧的列宽，名称列不用改。
	fn set_widths(&mut self, number: usize, divider: usize, width: impl Fn(usize) -> Option<f32>) {
		self.change_settings(number, false, |own| {
			for column in [divider - 1, divider] {
				if column > 0 {
					set_width(own, column, width(column));
				}
			}
		});
		self.restyle_tab(number);
	}

	/// 松开了表头或滚动条。`point` 为空是被打断了。
	pub(super) fn let_go(&mut self, point: Option<Point>) -> Result<()> {
		if let Some(point) = point {
			self.hold(point);
		}
		let Some(grip) = self.grip.take() else {
			return Ok(());
		};
		let _ = unsafe { ReleaseCapture() };
		let Some((screen, fence, _)) = self.find_tab(grip.number) else {
			return Ok(());
		};
		self.show_grabbed(screen, fence, None);
		if let (Spot::Column(column), Some(point)) = (grip.spot, point)
			&& self.part_under(screen, fence, point) == Some(grip.spot)
		{
			// 和资源管理器一样，点已经在用的那一列就反过来排。
			let field = FIELDS[column];
			let down = self.settings_of(grip.number).is_some_and(|own| own.sort_by == field && !own.sort_descending);
			self.run(Command::Set(grip.number, Change::Sort(field, down)))?;
		}
		self.update_hover();
		Ok(())
	}

	/// 双击分隔线，两侧的列恢复自动宽度。不是分隔线时返回假。
	pub(super) fn reset_widths(&mut self, screen: usize, fence: usize, point: Point) -> bool {
		let Some(Spot::Divider(divider)) = self.part_under(screen, fence, point) else {
			return false;
		};
		let number = self.screens[screen].fences[fence].tab().number;
		self.set_widths(number, divider, |_| None);
		self.update_hover();
		true
	}

	/// 平滑地滚动这么远。
	pub(super) fn scroll_by(&mut self, screen: usize, fence: usize, delta: i32) {
		let s = &mut self.screens[screen];
		let frame = s.frame(fence);
		let f = &mut s.fences[fence];
		let scroll = f.tab().scroll;
		// 连着滚时从上次的目标接着算，不丢格数。
		let target = f.scrolling.map_or(scroll, |m| m.to);
		let to = (target + delta).clamp(0, frame.max_scroll(&f.flow));
		if to != target {
			f.scrolling = Some(Roll { from: scroll, to, start: now() });
		}
	}
}
