//! 分区里的图标怎么排。规则与 WPF 版 `FenceWindow.Sort` 一致。

use std::cmp::Ordering;
use std::collections::{HashMap, HashSet};

use crate::files::compare_names;
use crate::scene::Item;
use crate::settings::{FenceSettings, FreeCell, Kept, SortField};
use crate::text::{fold, same};

/// 一个分区的排法。
#[derive(Clone, Copy)]
pub struct Order<'a> {
	pub by: SortField,
	pub descending: bool,
	pub custom: &'a [String],
	pub pinned: &'a [String],
	/// 桌面分区记完整路径（用户桌面和公共桌面可能有同名文件），映射分区只记文件名。
	pub full: bool,
}

impl Default for Order<'_> {
	fn default() -> Self {
		Self { by: SortField::Name, descending: false, custom: &[], pinned: &[], full: false }
	}
}

impl<'a> From<&'a FenceSettings> for Order<'a> {
	fn from(fence: &'a FenceSettings) -> Self {
		Self { by: fence.sort_by, descending: fence.sort_descending, custom: &fence.custom_order, pinned: &fence.pinned, full: !fence.is_portal }
	}
}

/// 自定义顺序和置顶里记一个项目用的键。
pub fn order_key(item: &Item, full: bool) -> String {
	let path = item.path.as_deref();
	let text = if full { path.map(|p| p.as_os_str()) } else { path.and_then(|p| p.file_name()) };
	text.unwrap_or_default().to_string_lossy().into_owned()
}

pub fn sort(items: &mut [Item], order: &Order) {
	let ranks = |keys: &[String]| {
		let mut ranks = HashMap::new();
		for (i, key) in keys.iter().enumerate() {
			ranks.entry(fold(key)).or_insert(i);
		}
		ranks
	};
	let (custom, pinned) = (ranks(if order.by == SortField::Custom { order.custom } else { &[] }), ranks(order.pinned));
	// 没有记下的排在最后。
	let rank = |ranks: &HashMap<String, usize>, item: &Item| if ranks.is_empty() { usize::MAX } else { ranks.get(&fold(&order_key(item, order.full))).copied().unwrap_or(usize::MAX) };
	let kind = |item: &Item| item.path.as_deref().and_then(|p| p.extension()).map(|e| e.to_ascii_lowercase());
	let compare = |a: &(usize, usize, Item), b: &(usize, usize, Item)| {
		// 置顶的按置顶的先后排在最前面。
		let first = a.0.cmp(&b.0);
		if first.is_ne() {
			return first;
		}
		// 自定义顺序完全按用户的摆放，其余的文件夹总在文件前面，倒着排也一样。
		if order.by != SortField::Custom && a.2.folder != b.2.folder {
			return b.2.folder.cmp(&a.2.folder);
		}
		let field = match order.by {
			SortField::Name => Ordering::Equal,
			SortField::Type => kind(&a.2).cmp(&kind(&b.2)),
			SortField::Size => a.2.size.cmp(&b.2.size),
			SortField::Modified => a.2.modified.cmp(&b.2.modified),
			SortField::Custom => a.1.cmp(&b.1),
		};
		let result = field.then_with(|| compare_names(&a.2.name, &b.2.name));
		if order.descending && order.by != SortField::Custom { result.reverse() } else { result }
	};
	let mut ranked: Vec<(usize, usize, Item)> = items.iter_mut().map(|item| (rank(&pinned, item), rank(&custom, item), std::mem::take(item))).collect();
	ranked.sort_by(compare);
	items.iter_mut().zip(ranked).for_each(|(to, from)| *to = from.2);
}

/// 自由摆放时把 `moving` 挪到第几列第几行：按现在的先后依次放进从 `target` 起没有被占的格子。
///
/// `recorded` 是记下的格子，`shown` 是显示着的图标现在在哪一格。返回的把所有图标的格子都记下来，没记过的不会因为别的图标挪动而跳位置。
/// 图标或间距调大以后原来那一列暂时放不下的，记录留着，等放得下了再回去。
///
/// 只有看得见的图标占着格子。看不见的可能是删掉了（#46），也可能只是藏起来了或者暂时读不到，格子看上去都是空的，别的图标可以放进去。
/// 它们的记录留在最后面，回来时格子还空着就回到原处，见 [`cells_of`]。
pub fn move_to_cell(recorded: &[FreeCell], shown: &[(String, (i32, i32))], moving: &[String], target: (i32, i32), columns: i32) -> Vec<FreeCell> {
	let mut records: HashMap<String, &FreeCell> = HashMap::new();
	for cell in recorded {
		records.entry(fold(&cell.key)).or_insert(cell);
	}
	let now: HashMap<String, i32> = shown.iter().map(|(key, (column, row))| (fold(key), row * columns + column)).collect();
	let extra = |key: &str, records: &HashMap<String, &FreeCell>| records.get(&fold(key)).map_or(Kept::NONE, |c| c.extra);
	let rank = |key: &String| now.get(&fold(key)).copied().unwrap_or(i32::MAX);
	let mut queue: Vec<&String> = Vec::new();
	for key in moving {
		if !queue.iter().any(|k| same(k, key)) {
			queue.push(key);
		}
	}
	// 新放进来的还没有显示，排在后面。
	queue.sort_by_key(|key| rank(key));
	let moved: HashSet<String> = queue.iter().map(|key| fold(key)).collect();
	let mut used: HashSet<(i32, i32)> = HashSet::new();
	let mut placed: Vec<FreeCell> = Vec::new();
	for (key, (column, row)) in shown.iter().filter(|(key, _)| !moved.contains(&fold(key))) {
		// 暂时排在别处的，占着现在的格子，记着原来的。
		used.insert((*column, *row));
		let squeezed = records.get(&fold(key)).filter(|c| c.column >= columns);
		placed.push(squeezed.map_or_else(|| FreeCell { key: key.clone(), column: *column, row: *row, extra: extra(key, &records) }, |c| (*c).clone()));
	}
	let mut next = target.1 * columns + target.0.clamp(0, columns - 1);
	for key in queue {
		while !used.insert((next % columns, next / columns)) {
			next += 1;
		}
		placed.push(FreeCell { key: key.clone(), column: next % columns, row: next / columns, extra: extra(key, &records) });
	}
	let hidden = |cell: &&FreeCell| records.remove(&fold(&cell.key)).is_some_and(|first| std::ptr::eq(first, *cell)) && !now.contains_key(&fold(&cell.key)) && !moved.contains(&fold(&cell.key));
	placed.extend(recorded.iter().filter(hidden).cloned());
	placed
}

/// 显示着的各个图标记在哪一格，键都 [`fold`] 过。两个记了同一格时，记录排在前面的优先，另一个当作没有记过，接在最后面。
pub fn cells_of(recorded: &[FreeCell], shown: impl IntoIterator<Item = String>) -> HashMap<String, (i32, i32)> {
	let shown: HashSet<String> = if recorded.is_empty() { HashSet::new() } else { shown.into_iter().map(|key| fold(&key)).collect() };
	let (mut cells, mut used) = (HashMap::new(), HashSet::new());
	for (key, cell) in recorded.iter().map(|c| (fold(&c.key), (c.column, c.row))) {
		if shown.contains(&key) && !cells.contains_key(&key) && used.insert(cell) {
			cells.insert(key, cell);
		}
	}
	cells
}

/// 格子已经给了排在前面的别的图标的记录，返回它们的键。
pub fn displaced(recorded: &[FreeCell]) -> Vec<String> {
	let mut used = HashSet::new();
	recorded.iter().filter(|c| !used.insert((c.column, c.row))).map(|c| c.key.clone()).collect()
}

/// 把 `moving` 插到显示着的 `shown` 的第 `index` 个前面。被拖走的在插入点之前时，插入点跟着前移。
pub fn insert(shown: &[String], moving: &[String], index: usize) -> Vec<String> {
	let moved: Vec<String> = moving.iter().map(|k| fold(k)).collect();
	let stays = |key: &&String| !moved.contains(&fold(key));
	let index = index.min(shown.len());
	let before = shown[..index].iter().filter(stays);
	before.chain(moving).chain(shown[index..].iter().filter(stays)).cloned().collect()
}

#[cfg(test)]
mod tests {
	use std::path::PathBuf;

	use super::*;

	#[test]
	fn moves_into_free_cells_only() {
		let cell = |key: &str, column, row| FreeCell { key: key.to_owned(), column, row, ..Default::default() };
		let shown: Vec<_> = [("a", (0, 0)), ("b", (1, 0)), ("c", (2, 0)), ("d", (0, 1))].map(|(k, c)| (k.to_owned(), c)).into();
		let go = |recorded: &[FreeCell], moving: &[&str], target| {
			let moving: Vec<String> = moving.iter().map(|k| (*k).to_owned()).collect();
			let mut all: Vec<(String, i32, i32)> = move_to_cell(recorded, &shown, &moving, target, 3).into_iter().map(|c| (c.key, c.column, c.row)).collect();
			all.sort();
			all
		};
		let at = |k: &str, c, r| (k.to_owned(), c, r);
		// 挪到空格，别的都记在原处。
		assert_eq!(go(&[], &["a"], (2, 2)), [at("a", 2, 2), at("b", 1, 0), at("c", 2, 0), at("d", 0, 1)]);
		// 目标被占着就往后找，几个一起挪时保持现在的先后，自己让出来的格子可以用。
		assert_eq!(go(&[], &["C", "a"], (0, 0)), [at("C", 2, 0), at("a", 0, 0), at("b", 1, 0), at("d", 0, 1)]);
		// 暂时放不下的 a 留着原来的记录，现在占着的格子别人不能用。
		assert_eq!(go(&[cell("a", 9, 9)], &["d"], (0, 0)), [at("a", 9, 9), at("b", 1, 0), at("c", 2, 0), at("d", 0, 1)]);
		// 新来的排在后面。看不到的图标留着记录，格子让给别人。
		assert_eq!(go(&[cell("gone", 2, 2), cell("a", 9, 9)], &["new", "d"], (0, 1)), [at("a", 9, 9), at("b", 1, 0), at("c", 2, 0), at("d", 0, 1), at("gone", 2, 2), at("new", 1, 1)]);
		assert_eq!(go(&[cell("gone", 1, 1)], &["new"], (1, 1)), [at("a", 0, 0), at("b", 1, 0), at("c", 2, 0), at("d", 0, 1), at("gone", 1, 1), at("new", 1, 1)]);
		// 比现在的列数还靠右的记录放不下，不占格子。
		assert_eq!(go(&[cell("far", 5, 0)], &["a"], (5, 1)).last(), Some(&at("far", 5, 0)));
	}

	/// 看不到的图标回来时，格子还空着就回到原处，已经给了别的图标就接在最后面。
	#[test]
	fn hidden_icons_give_way() {
		let cell = |key: &str, column, row| FreeCell { key: key.to_owned(), column, row, ..Default::default() };
		let shown = [("a".to_owned(), (0, 0)), ("b".to_owned(), (1, 0))];
		// 同一个键记了两次的只认前一条。
		let recorded = [cell("走了", 1, 1), cell("A", 0, 0), cell("走了", 2, 2), cell("b", 1, 0), cell("别处", 2, 1)];
		let cells = move_to_cell(&recorded, &shown, &["b".to_owned()], (1, 1), 3);
		assert_eq!(cells, [cell("a", 0, 0), cell("b", 1, 1), cell("走了", 1, 1), cell("别处", 2, 1)]);
		assert_eq!(displaced(&cells), ["走了"]);
		let all = |keys: &[&str]| cells_of(&cells, keys.iter().map(|k| (*k).to_owned()));
		assert_eq!(all(&["a", "B", "走了", "别处"]), HashMap::from([("a", (0, 0)), ("b", (1, 1)), ("别处", (2, 1))].map(|(k, c)| (fold(k), c))));
		// 占着格子的那个不在了，就回到原处。
		assert_eq!(all(&["a", "走了"]).get("走了"), Some(&(1, 1)));
		assert!(cells_of(&[], ["a".to_owned()]).is_empty());
	}

	fn item(name: &str, folder: bool, size: u64) -> Item {
		Item { name: name.to_owned(), path: Some(PathBuf::from(format!("C:\\桌面\\{name}"))), folder, size, ..Default::default() }
	}

	fn names(order: &Order) -> Vec<String> {
		let mut items = [item("文件 10", false, 5), item("文件 2", false, 9), item("乙", true, 0), item("Alpha", false, 7), item("甲", true, 0)];
		sort(&mut items, order);
		items.into_iter().map(|i| i.name).collect()
	}

	#[test]
	fn inserting_moves_icons_together() {
		let list = |text: &str| text.split(' ').map(str::to_owned).collect::<Vec<_>>();
		assert_eq!(insert(&list("a b c d e"), &list("B D"), 4), list("a c B D e"));
		assert_eq!(insert(&list("a b c"), &list("c"), 0), list("c a b"));
		assert_eq!(insert(&list("a b c"), &list("x"), 9), list("a b c x"));
	}

	#[test]
	fn folders_first_then_names_by_number() {
		assert_eq!(names(&Order::default()), ["甲", "乙", "Alpha", "文件 2", "文件 10"]);
	}

	#[test]
	fn descending_keeps_folders_first() {
		assert_eq!(names(&Order { by: SortField::Size, descending: true, ..Default::default() }), ["乙", "甲", "文件 2", "Alpha", "文件 10"]);
	}

	#[test]
	fn custom_order_and_pins() {
		let custom = ["文件 10", "甲"].map(str::to_owned);
		// 没记下的排在后面，仍按名称。
		let order = Order { by: SortField::Custom, custom: &custom, ..Default::default() };
		assert_eq!(names(&order), ["文件 10", "甲", "Alpha", "文件 2", "乙"]);
		let pinned = ["C:\\桌面\\ALPHA"].map(str::to_owned);
		assert_eq!(names(&Order { pinned: &pinned, full: true, ..Default::default() }), ["Alpha", "甲", "乙", "文件 2", "文件 10"]);
	}
}
