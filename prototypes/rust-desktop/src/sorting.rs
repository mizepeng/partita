//! 分区里的图标怎么排。规则与 WPF 版 `FenceWindow.Sort` 一致。

use std::cmp::Ordering;
use std::collections::HashMap;

use crate::files::compare_names;
use crate::scene::Item;
use crate::settings::{FenceSettings, SortField};
use crate::text::fold;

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
