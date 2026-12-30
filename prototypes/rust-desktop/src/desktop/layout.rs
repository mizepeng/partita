//! 散放图标排在哪里。都是纯计算，坐标是屏幕物理像素，「格子」指格子的左上角。
//!
//! 资源管理器不知道分区在哪，会把图标排到分区底下，这里负责让开。规则与 WPF 版 `Services/DesktopTakeover.cs` 一致。

use std::collections::{HashMap, HashSet};

use serde::{Deserialize, Serialize};

use crate::disk::Disk;
use crate::model::{Point, Rect};
use crate::text::{fold, same};

/// 资源管理器桌面上的一个项目。
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Entry {
	/// 完整解析名：文件是完整路径，此电脑等系统图标是 `::{CLSID}`。
	pub key: String,
	pub name: String,
	/// 真正放在桌面文件夹里的文件或文件夹。其余的按系统图标处理，不能当文件删除或移动。
	pub file: bool,
	pub folder: bool,
	/// 在图标列表里的位置，相对列表左上角。
	pub at: Point,
	/// 系统图标现在用哪张图。回收站空和满时不同，变了才重新加载。
	pub icon: Option<String>,
	pub can_rename: bool,
	pub can_delete: bool,
	/// 有隐藏属性。
	#[serde(default)]
	pub hidden: bool,
	/// Windhawk 模组放的磁盘图标，见 [`crate::disk`]。
	#[serde(default, skip_serializing_if = "Option::is_none")]
	pub disk: Option<Disk>,
}

/// 本程序给桌面上的一个项目改了名：原来和现在的完整路径、显示的名称，和记到什么时候。
#[derive(Clone, Debug, PartialEq)]
pub struct Renamed {
	pub from: String,
	pub to: String,
	pub shown: String,
	pub until: f64,
}

/// 一次读到的桌面图标视图。
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Snapshot {
	pub auto_arrange: bool,
	/// 格子间距，物理像素。
	pub spacing: Point,
	/// 与缩放无关，中等图标是 48。
	pub icon_size: i32,
	/// 图标列表在屏幕上的范围。
	pub list: Rect,
	pub items: Vec<Entry>,
}

/// 一个显示器。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Monitor {
	pub area: Rect,
	pub work: Rect,
	pub scale: f32,
}

/// 一批要写回资源管理器的位置，按先后顺序摆。
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Moves {
	pub keys: Vec<String>,
	/// 目标格子，写回前用 [`Snapshot::position`] 换算。
	pub cells: Vec<Point>,
}

impl Moves {
	fn push(&mut self, key: &str, cell: Point) {
		self.keys.push(key.to_owned());
		self.cells.push(cell);
	}

	pub fn is_empty(&self) -> bool {
		self.keys.is_empty()
	}
}

/// 离这一点最近的显示器，在里面就是它自己。
pub fn nearest(monitors: &[Monitor], point: Point) -> Option<&Monitor> {
	let distance = |m: &&Monitor| {
		let outside = |value: i32, low: i32, high: i32| i64::from((low - value).max(value - high + 1).max(0));
		let (x, y) = (outside(point.x, m.area.left, m.area.right), outside(point.y, m.area.top, m.area.bottom));
		x * x + y * y
	};
	monitors.iter().min_by_key(distance)
}

/// 从首格起逐列排满的图标。
struct Packed {
	origin: Point,
	rows: i32,
	/// 每个图标在第几列、第几行。
	grid: Vec<(i32, i32)>,
}

impl Snapshot {
	/// 本程序改过名的项目，列表里可能还是改名以前的样子，先换成新的。换过来的，和早就过了时限的，不用再记着。
	pub fn catch_up(&mut self, renamed: &mut Vec<Renamed>, at: f64) {
		renamed.retain(|r| {
			if self.find(&r.to).is_some() || at > r.until {
				return false;
			}
			if let Some(old) = self.items.iter_mut().find(|e| same(&e.key, &r.from)) {
				(old.key, old.name) = (r.to.clone(), r.shown.clone());
			}
			true
		});
	}

	pub fn find(&self, key: &str) -> Option<&Entry> {
		let key = fold(key);
		self.items.iter().find(|e| fold(&e.key) == key)
	}

	fn valid(&self) -> bool {
		self.spacing.x > 0 && self.spacing.y > 0
	}

	/// 自动排列时报告的就是格子左上角。关掉以后报告的是图像左边缘、比图像顶端高约 2 DIP 的地方（实测）。
	fn offset(&self, monitors: &[Monitor], near: Point) -> (i32, i32) {
		if self.auto_arrange {
			return (0, 0);
		}
		let scale = nearest(monitors, near).map_or(1.0, |m| m.scale);
		let icon = (self.icon_size as f32 * scale).round() as i32;
		(((self.spacing.x - icon) / 2).max(0), (2.0 * scale).round() as i32)
	}

	/// 资源管理器报告的位置换成格子。
	pub fn cell(&self, monitors: &[Monitor], at: Point) -> Point {
		let point = Point { x: self.list.left + at.x, y: self.list.top + at.y };
		let (dx, dy) = self.offset(monitors, point);
		Point { x: point.x - dx, y: point.y + dy }
	}

	/// 格子换回资源管理器的位置。
	pub fn position(&self, monitors: &[Monitor], cell: Point) -> Point {
		let (dx, dy) = self.offset(monitors, cell);
		Point { x: cell.x + dx - self.list.left, y: cell.y - dy - self.list.top }
	}

	/// 格子去掉边缘的八分之一。只压到边上一点点，不算挡住。
	fn inner(&self, cell: Point) -> Rect {
		let (x, y) = (self.spacing.x / 8, self.spacing.y / 8);
		Rect { left: cell.x + x, top: cell.y + y, right: cell.x + self.spacing.x - x, bottom: cell.y + self.spacing.y - y }
	}

	fn covered(&self, fences: &[Rect], cell: Point) -> bool {
		let inner = self.inner(cell);
		fences.iter().any(|f| f.intersect(inner).is_some())
	}

	/// 从首格起一列一列往下取 `count` 个没被分区挡住的格子。
	fn free_cells(&self, origin: Point, rows: i32, fences: &[Rect], count: usize) -> Vec<Point> {
		let at = |index: i32| Point { x: origin.x + index / rows * self.spacing.x, y: origin.y + index % rows * self.spacing.y };
		// 屏幕被分区占满时不能一直找下去。
		let limit = count as i32 + rows * 100;
		let mut index = 0;
		let mut cells = Vec::with_capacity(count);
		while cells.len() < count {
			while index < limit && self.covered(fences, at(index)) {
				index += 1;
			}
			cells.push(at(index));
			index += 1;
		}
		cells
	}

	/// 散放图标各画在哪一格，按排列顺序返回。`loose` 是它们在 `items` 里的序号。
	///
	/// 自动排列时按资源管理器的顺序重新排开，跳过被分区挡住的格子。关着时就放在它报告的位置。
	pub fn arrange(&self, monitors: &[Monitor], loose: &[usize], fences: &[Rect]) -> Vec<(usize, Point)> {
		if !self.auto_arrange || loose.is_empty() || !self.valid() {
			return loose.iter().map(|&i| (i, self.cell(monitors, self.items[i].at))).collect();
		}
		// 首格取全部图标里的最小位置。原来排在那里的图标进了分区，格子也不跟着变。
		let origin = Point {
			x: self.list.left + self.items.iter().map(|e| e.at.x).min().unwrap_or(0),
			y: self.list.top + self.items.iter().map(|e| e.at.y).min().unwrap_or(0),
		};
		let rows = self.rows(monitors, origin);
		let mut order = loose.to_vec();
		order.sort_by_key(|&i| (self.items[i].at.x, self.items[i].at.y));
		order.into_iter().zip(self.free_cells(origin, rows, fences, loose.len())).collect()
	}

	/// 每列能放几行。
	fn rows(&self, monitors: &[Monitor], origin: Point) -> i32 {
		nearest(monitors, origin).map_or(1, |m| ((m.work.bottom - origin.y) / self.spacing.y).max(1))
	}

	/// 关着自动排列时，新图标落在分区底下就挪到同一个显示器上最近的空格。用户摆好的不动。
	///
	/// `fresh` 是新出现的散放图标。分区里的图标在资源管理器里仍占着原来的格子，写到那里会被顺延，所以也算占用。
	pub fn move_out(&self, monitors: &[Monitor], fresh: &[usize], fences: &[Rect]) -> Moves {
		let mut moves = Moves::default();
		if self.auto_arrange || !self.valid() {
			return moves;
		}
		let cells = |i: usize| self.cell(monitors, self.items[i].at);
		let mut occupied: Vec<Rect> = (0..self.items.len()).filter(|i| !fresh.contains(i)).map(|i| self.inner(cells(i))).collect();
		for &index in fresh {
			let cell = cells(index);
			if !self.covered(fences, cell) {
				occupied.push(self.inner(cell));
				continue;
			}
			let Some(monitor) = nearest(monitors, cell) else {
				continue;
			};
			// 以原来的格子为准往外找，和资源管理器的网格对得上。
			let free = |c: Point| !self.covered(fences, c) && !occupied.iter().any(|o| o.intersect(self.inner(c)).is_some());
			let line = |from: i32, low: i32, high: i32, step: i32| (from - (from - low) / step * step..=high - step).step_by(step as usize);
			let work = monitor.work;
			let best = line(cell.x, work.left, work.right, self.spacing.x)
				.flat_map(|x| line(cell.y, work.top, work.bottom, self.spacing.y).map(move |y| Point { x, y }))
				.filter(|&c| free(c))
				.min_by_key(|c| i64::from(c.x - cell.x).pow(2) + i64::from(c.y - cell.y).pow(2));
			if let Some(best) = best {
				occupied.push(self.inner(best));
				moves.push(&self.items[index].key, best);
			}
		}
		moves
	}

	/// 全部图标是不是恰好从首格起逐列排满，中间没有空格。「排序方式」排出来就是这样。
	fn packed(&self, monitors: &[Monitor]) -> Option<Packed> {
		let cells: Vec<Point> = self.items.iter().map(|e| self.cell(monitors, e.at)).collect();
		let origin = Point { x: cells.iter().map(|c| c.x).min()?, y: cells.iter().map(|c| c.y).min()? };
		let along = |distance: i32, step: i32| {
			let index = (f64::from(distance) / f64::from(step)).round() as i32;
			((distance - index * step).abs() <= step / 8).then_some(index)
		};
		let grid: Vec<(i32, i32)> =
			cells.iter().map(|c| Some((along(c.x - origin.x, self.spacing.x)?, along(c.y - origin.y, self.spacing.y)?))).collect::<Option<_>>()?;
		let mut ordered = grid.clone();
		ordered.sort_unstable();
		let mut rows = ordered.iter().filter(|g| g.0 == 0).count() as i32;
		if ordered.last()?.0 == 0 {
			// 只有一列，看不出每列排几行。
			rows = rows.max(self.rows(monitors, origin));
		}
		let full = ordered.iter().enumerate().all(|(i, &g)| g == (i as i32 / rows, i as i32 % rows));
		full.then_some(Packed { origin, rows, grid })
	}

	/// 关着自动排列时用户点了「排序方式」，或者刚关掉自动排列，图标会排进分区底下。
	/// 认出来以后按新的顺序重新排开，返回要挪的图标。没认出来返回空。
	///
	/// 菜单在资源管理器里，只能按结果认：视图设置没变，至少两个图标换了格子，全部图标又恰好逐列排满。
	pub fn arrange_around(&self, before: &Self, monitors: &[Monitor], fenced: &HashSet<String>, fences: &[Rect]) -> Option<Moves> {
		let same_view = self.spacing == before.spacing && self.icon_size == before.icon_size && self.list == before.list;
		if self.auto_arrange || self.items.len() < 2 || !self.valid() || !same_view {
			return None;
		}
		if !before.auto_arrange {
			let old: HashMap<String, Point> = before.items.iter().map(|e| (fold(&e.key), e.at)).collect();
			let changed = self.items.iter().filter(|e| old.get(&fold(&e.key)).is_some_and(|at| *at != e.at)).count();
			if changed < 2 {
				return None;
			}
		}
		let Packed { origin, rows, grid } = self.packed(monitors)?;
		let cell_at = |(column, row): (i32, i32)| Point { x: origin.x + column * self.spacing.x, y: origin.y + row * self.spacing.y };
		let mut loose: Vec<usize> = (0..self.items.len()).filter(|&i| !fenced.contains(&fold(&self.items[i].key))).collect();
		loose.sort_by_key(|&i| grid[i]);
		let targets: HashMap<usize, (i32, i32)> = loose
			.iter()
			.zip(self.free_cells(origin, rows, fences, loose.len()))
			.map(|(&i, c)| (i, ((c.x - origin.x) / self.spacing.x, (c.y - origin.y) / self.spacing.y)))
			.collect();
		let wanted: HashSet<(i32, i32)> = targets.values().copied().collect();
		let mut occupied: HashSet<(i32, i32)> = grid.iter().copied().collect();
		let mut moves = Moves::default();
		// 分区里的图标占着散放图标要去的格子，写过去会被顺延，先把它们挪到没人要的格子上。
		let mut blocking: Vec<usize> = (0..self.items.len()).filter(|i| !targets.contains_key(i) && wanted.contains(&grid[*i])).collect();
		blocking.sort_by_key(|&i| grid[i]);
		let mut spare = (0..).map(|i| (i / rows, i % rows));
		for index in blocking {
			let to = spare.find(|g| !occupied.contains(g) && !wanted.contains(g))?;
			occupied.remove(&grid[index]);
			occupied.insert(to);
			moves.push(&self.items[index].key, cell_at(to));
		}
		// 每一轮先摆那些目标格子已经空出来的。
		let mut waiting: Vec<usize> = loose.into_iter().filter(|i| targets[i] != grid[*i]).collect();
		while !waiting.is_empty() {
			let (mut ready, rest): (Vec<_>, Vec<_>) = waiting.iter().partition(|i| !occupied.contains(&targets[i]));
			waiting = rest;
			if ready.is_empty() {
				// 先后次序和格子次序一致，不会互相占着，这里只防万一。
				ready = std::mem::take(&mut waiting);
			}
			for index in ready {
				occupied.remove(&grid[index]);
				occupied.insert(targets[&index]);
				moves.push(&self.items[index].key, cell_at(targets[&index]));
			}
		}
		Some(moves)
	}

	/// 拖着图标松手后各放到哪一格。
	///
	/// 从桌面拖来的带着原来的格子，保持相对位置一起平移 `offset`；从分区或别处来的从松手处往下排开。
	/// 分区里的图标占着目标格子时，让它换到被拖图标空出来的位置上，否则会被挤到旁边。
	pub fn drop_at(&self, monitors: &[Monitor], dragged: &[(String, Option<Point>)], offset: Point, cursor: Point, fenced: &HashSet<String>) -> Moves {
		let mut moves = Moves::default();
		let mut stacked = 0;
		for (key, from) in dragged {
			let cell = match from {
				Some(from) => Point { x: from.x + offset.x, y: from.y + offset.y },
				None => {
					stacked += 1;
					Point { x: cursor.x - self.spacing.x / 2, y: cursor.y - self.spacing.y / 4 + (stacked - 1) * self.spacing.y }
				}
			};
			moves.push(key, cell);
		}
		if self.auto_arrange {
			return moves;
		}
		let moving: HashSet<String> = moves.keys.iter().map(|k| fold(k)).collect();
		let mut vacated = moves.keys.iter().filter_map(|k| self.find(k)).map(|e| self.cell(monitors, e.at));
		let mut swapped = Moves::default();
		for target in &moves.cells {
			let near = |e: &&Entry| {
				let cell = self.cell(monitors, e.at);
				(cell.x - target.x).abs() < self.spacing.x / 2 && (cell.y - target.y).abs() < self.spacing.y / 2
			};
			let occupant = self.items.iter().filter(|e| fenced.contains(&fold(&e.key)) && !moving.contains(&fold(&e.key)) && !swapped.keys.contains(&e.key)).find(near);
			if let Some(occupant) = occupant
				&& let Some(cell) = vacated.next()
			{
				swapped.push(&occupant.key, cell);
			}
		}
		swapped.keys.append(&mut moves.keys);
		swapped.cells.append(&mut moves.cells);
		swapped
	}

	/// 资源管理器按图标列表自己的缩放换算间距，隐藏期间会停在旧值，图标却已经按新比例排好。
	/// 自动排列时以同一列相邻图标的距离为准，算不出来就按两边缩放的比例换算。
	pub fn correct_spacing(&mut self, list_dpi: u32, monitor_dpi: u32) {
		let step = if self.auto_arrange { self.row_step() } else { None };
		let factor = match step {
			Some(step) if self.spacing.y > 0 => f64::from(step) / f64::from(self.spacing.y),
			_ if list_dpi > 0 && monitor_dpi > 0 => f64::from(monitor_dpi) / f64::from(list_dpi),
			_ => 1.0,
		};
		if (factor - 1.0).abs() >= 0.01 {
			self.spacing = Point { x: (f64::from(self.spacing.x) * factor).round() as i32, y: (f64::from(self.spacing.y) * factor).round() as i32 };
		}
	}

	/// 同一列里相邻两个图标的最小距离。
	fn row_step(&self) -> Option<i32> {
		let mut places: Vec<(i32, i32)> = self.items.iter().map(|e| (e.at.x, e.at.y)).collect();
		places.sort_unstable();
		places.windows(2).filter(|p| p[0].0 == p[1].0 && p[1].1 > p[0].1).map(|p| p[1].1 - p[0].1).min()
	}
}

#[cfg(test)]
mod tests {
	use super::*;

	const MONITOR: Monitor = Monitor { area: Rect::new(0, 0, 1000, 1000), work: Rect::new(0, 0, 1000, 950), scale: 1.0 };

	const fn at(x: i32, y: i32) -> Point {
		Point { x, y }
	}

	/// 间距 100，图标 48，每列 9 行。`cells` 是各图标所在的列和行。
	fn snapshot(auto_arrange: bool, cells: &[(i32, i32)]) -> Snapshot {
		let mut result = Snapshot { auto_arrange, spacing: at(100, 100), icon_size: 48, list: Rect::new(0, 0, 1000, 1000), items: Vec::new() };
		for (i, &(column, row)) in cells.iter().enumerate() {
			let at = result.position(&[MONITOR], at(column * 100, row * 100));
			let key = format!("C:\\桌面\\{i}");
			result.items.push(Entry { name: i.to_string(), key, file: true, folder: false, at, icon: None, can_rename: true, can_delete: true, hidden: false, disk: None });
		}
		result
	}

	fn column(count: i32) -> Vec<(i32, i32)> {
		(0..count).map(|i| (i / 9, i % 9)).collect()
	}

	fn cells(moves: &Moves) -> Vec<(&str, i32, i32)> {
		moves.keys.iter().zip(&moves.cells).map(|(k, c)| (k.rsplit('\\').next().unwrap(), c.x / 100, c.y / 100)).collect()
	}

	fn keys(items: &[i32]) -> HashSet<String> {
		items.iter().map(|i| fold(&format!("C:\\桌面\\{i}"))).collect()
	}

	#[test]
	fn late_lists_keep_the_new_name() {
		let mut late = snapshot(true, &[(0, 0), (0, 1)]);
		let renamed = Renamed { from: "C:\\桌面\\1".to_owned(), to: "C:\\桌面\\新".to_owned(), shown: "新".to_owned(), until: 5.0 };
		let mut waiting = vec![renamed];
		// 列表还是旧的：换成新名称，继续记着。
		late.catch_up(&mut waiting, 1.0);
		assert_eq!((late.items[1].name.as_str(), waiting.len()), ("新", 1));
		// 列表跟上了：不用再记。
		late.catch_up(&mut waiting, 1.0);
		assert!(waiting.is_empty());
	}

	#[test]
	fn old_renames_are_forgotten() {
		let mut list = snapshot(true, &[(0, 0), (0, 1)]);
		let mut waiting = vec![Renamed { from: "C:\\桌面\\1".to_owned(), to: "C:\\桌面\\新".to_owned(), shown: "新".to_owned(), until: 5.0 }];
		// 过了时限，用户可能又改回去了，照列表的来。
		list.catch_up(&mut waiting, 6.0);
		assert_eq!((list.items[1].name.as_str(), waiting.len()), ("1", 0));
	}

	#[test]
	fn positions_convert_both_ways() {
		let free = snapshot(false, &[(2, 3)]);
		// 图标左边缘比格子多 (100 - 48) / 2，上边比格子高 2。
		assert_eq!(free.items[0].at, at(226, 298));
		assert_eq!(free.cell(&[MONITOR], free.items[0].at), at(200, 300));
		assert_eq!(snapshot(true, &[(2, 3)]).items[0].at, at(200, 300));
	}

	#[test]
	fn the_nearest_monitor_is_used_outside_the_screens() {
		let right = Monitor { area: Rect::new(1000, 0, 500, 500), work: Rect::new(1000, 0, 500, 460), scale: 1.5 };
		let both = [MONITOR, right];
		assert_eq!(nearest(&both, at(1200, 100)), Some(&right));
		assert_eq!(nearest(&both, at(999, 100)), Some(&MONITOR));
		assert_eq!(nearest(&both, at(1100, 700)), Some(&MONITOR));
		assert_eq!(nearest(&both, at(1700, 700)), Some(&right));
	}

	#[test]
	fn auto_arrange_skips_fences() {
		let view = snapshot(true, &column(12));
		let fence = Rect::new(0, 100, 100, 200);
		let placed = view.arrange(&[MONITOR], &[0, 1, 2, 3, 11], &[fence]);
		let cells: Vec<(usize, i32, i32)> = placed.iter().map(|(i, c)| (*i, c.x / 100, c.y / 100)).collect();
		assert_eq!(cells, [(0, 0, 0), (1, 0, 3), (2, 0, 4), (3, 0, 5), (11, 0, 6)]);
		// 只压到边上一点点不算挡住。
		let edge = Rect::new(0, 100, 100, 12);
		assert_eq!(view.arrange(&[MONITOR], &[0, 1], &[edge])[1].1, at(0, 100));
	}

	#[test]
	fn a_full_screen_of_fences_still_ends() {
		let view = snapshot(true, &column(5));
		assert_eq!(view.arrange(&[MONITOR], &[0, 1, 2, 3, 4], &[Rect::new(-9999, -9999, 99999, 99999)]).len(), 5);
	}

	#[test]
	fn new_icons_leave_covered_cells() {
		let view = snapshot(false, &[(0, 0), (0, 1), (1, 1)]);
		let fence = Rect::new(0, 100, 100, 100);
		// 最近的 (0, 0) 和 (1, 1) 都有图标，只剩下面。
		assert_eq!(cells(&view.move_out(&[MONITOR], &[1], &[fence])), [("1", 0, 2)]);
		assert!(view.move_out(&[MONITOR], &[0, 2], &[fence]).is_empty());
		assert!(snapshot(true, &[(0, 0), (0, 1)]).move_out(&[MONITOR], &[1], &[fence]).is_empty());
		// 两个新图标不会挪到同一格。
		let both = snapshot(false, &[(0, 1), (0, 1)]);
		let moves = both.move_out(&[MONITOR], &[0, 1], &[fence]);
		assert_ne!(moves.cells[0], moves.cells[1]);
	}

	#[test]
	fn sorting_is_recognized_and_fences_are_avoided() {
		let before = snapshot(false, &[(5, 5), (3, 2), (0, 0), (0, 1)]);
		let after = snapshot(false, &[(0, 0), (0, 1), (0, 2), (0, 3)]);
		let fence = Rect::new(0, 0, 100, 100);
		// 0 在分区里，占着首格，那里本来就被分区盖住。
		let moves = after.arrange_around(&before, &[MONITOR], &keys(&[0]), &[fence]).unwrap();
		assert!(moves.is_empty());
		// 没有图标在分区里时整体往下顺一格，先挪最后一个。
		let moves = after.arrange_around(&before, &[MONITOR], &keys(&[]), &[fence]).unwrap();
		assert_eq!(cells(&moves), [("3", 0, 4), ("2", 0, 3), ("1", 0, 2), ("0", 0, 1)]);
	}

	#[test]
	fn fenced_icons_make_room_first() {
		let before = snapshot(true, &column(4));
		let after = snapshot(false, &column(4));
		// 1 在分区里却占着第二格，2 和 3 往前补，1 先让到没人要的格子。
		let moves = after.arrange_around(&before, &[MONITOR], &keys(&[1]), &[]).unwrap();
		assert_eq!(cells(&moves), [("1", 0, 4), ("2", 0, 1), ("3", 0, 2)]);
	}

	#[test]
	fn dragging_is_not_mistaken_for_sorting() {
		let before = snapshot(false, &column(4));
		// 只动了一个。
		assert_eq!(snapshot(false, &[(0, 0), (0, 1), (0, 2), (4, 4)]).arrange_around(&before, &[MONITOR], &keys(&[]), &[]), None);
		// 动了两个但没有排满。
		assert_eq!(snapshot(false, &[(0, 0), (0, 1), (3, 3), (4, 4)]).arrange_around(&before, &[MONITOR], &keys(&[]), &[]), None);
		// 换了图标大小。
		let mut larger = snapshot(false, &[(0, 1), (0, 0), (0, 2), (0, 3)]);
		assert!(larger.arrange_around(&before, &[MONITOR], &keys(&[]), &[]).is_some());
		larger.icon_size = 96;
		assert_eq!(larger.arrange_around(&before, &[MONITOR], &keys(&[]), &[]), None);
	}

	#[test]
	fn dropping_moves_together_or_stacks() {
		let view = snapshot(false, &[(0, 0), (1, 1), (4, 4)]);
		let name = |i: i32| format!("C:\\桌面\\{i}");
		let moves = view.drop_at(&[MONITOR], &[(name(0), Some(at(0, 0))), (name(1), Some(at(100, 100)))], at(300, 300), at(0, 0), &keys(&[2]));
		// 2 在分区里，占着 (4, 4)，换到 0 空出来的位置。
		assert_eq!(cells(&moves), [("2", 0, 0), ("0", 3, 3), ("1", 4, 4)]);
		let moves = view.drop_at(&[MONITOR], &[(name(0), None), (name(1), None)], at(0, 0), at(650, 625), &keys(&[]));
		assert_eq!(moves.cells, [at(600, 600), at(600, 700)]);
	}

	#[test]
	fn stale_spacing_is_corrected() {
		let mut view = snapshot(true, &column(4));
		view.spacing = at(50, 50);
		view.correct_spacing(96, 96);
		assert_eq!(view.spacing, at(100, 100));
		// 关着自动排列时看不出来，按缩放换算。
		let mut view = snapshot(false, &column(4));
		view.correct_spacing(96, 144);
		assert_eq!(view.spacing, at(150, 150));
		view.correct_spacing(144, 144);
		assert_eq!(view.spacing, at(150, 150));
	}
}
