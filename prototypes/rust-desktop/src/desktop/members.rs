//! 桌面上的图标归哪个分区。只改记录，不动文件。规则与 WPF 版 `Services/FenceManager.cs` 一致。

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use super::layout::Snapshot;
use crate::metrics::log;
use crate::text::{fold, same};
use crate::settings::FenceSettings;

/// 文件从桌面上消失这么久以后才移出分区。替换、同步文件时会短暂消失一下。
const GRACE: f64 = 10.0;

/// 所有桌面分区的成员，键都 [`fold`] 过。
pub fn fenced(fences: &[FenceSettings]) -> HashSet<String> {
	fences.iter().filter(|f| !f.is_portal).flat_map(|f| &f.members).map(|k| fold(k)).collect()
}

/// 把图标归入第 `target` 个分区，空的是放回桌面。同一个图标只属于一个分区。
pub fn assign(fences: &mut [FenceSettings], target: Option<usize>, keys: &[String]) {
	let moving: HashSet<String> = keys.iter().map(|k| fold(k)).collect();
	let moves = |key: &str| moving.contains(&fold(key));
	for (_, fence) in fences.iter_mut().enumerate().filter(|(i, f)| !f.is_portal && Some(*i) != target) {
		fence.members.retain(|k| !moves(k));
		fence.forget_keys(moves);
	}
	if let Some(fence) = target.map(|i| &mut fences[i]) {
		for key in keys {
			if !fence.members.iter().any(|m| same(m, key)) {
				fence.members.push(key.clone());
			}
		}
	}
}

/// 桌面上的文件改了名，在分区里留在原来的位置。返回有没有变。
pub fn rename(fences: &mut [FenceSettings], from: &str, to: &str) -> bool {
	let mut changed = false;
	for fence in fences.iter_mut().filter(|f| !f.is_portal) {
		if let Some(member) = fence.members.iter_mut().find(|m| same(m, from)) {
			*member = to.to_owned();
			fence.rename_key(from, to);
			changed = true;
		}
	}
	changed
}

/// 收拾已经不在桌面上的成员。
#[derive(Default)]
pub struct Missing(HashMap<String, f64>);

impl Missing {
	/// 桌面文件夹搬走后（如 OneDrive 的「备份桌面」），成员换成新位置上的同名项目；文件真的没了的，过一阵子移出分区。
	///
	/// 不移出的话，以后桌面上出现同名文件时会被自动拉进分区。系统图标只是可能被设置成不显示，一律保留。
	/// 所在的文件夹也不在的可能只是暂时接不上，比如桌面在断开的网络位置上，也留着。
	///
	/// 已经不是成员的顺序、置顶和格子记录一起去掉，以前的版本留下的也在这里清掉（#46）。返回有没有变。
	pub fn tidy(&mut self, fences: &mut [FenceSettings], snapshot: &Snapshot, desktops: &[PathBuf], at: f64, exists: impl Fn(&Path) -> bool) -> bool {
		let mut changed = remap(fences, snapshot, desktops, &exists);
		let shown: HashSet<String> = snapshot.items.iter().map(|e| fold(&e.key)).collect();
		let mut waiting = HashMap::new();
		for fence in fences.iter_mut().filter(|f| !f.is_portal) {
			let before = fence.members.len();
			fence.members.retain(|member| {
				let (key, path) = (fold(member), Path::new(member));
				if shown.contains(&key) || !path.is_absolute() || exists(path) || !path.parent().is_some_and(&exists) {
					return true;
				}
				let since = self.0.get(&key).copied().unwrap_or(at);
				let stays = at - since <= GRACE;
				if stays {
					waiting.insert(key, since);
				}
				stays
			});
			changed |= fence.members.len() != before;
			let members: HashSet<String> = fence.members.iter().map(|m| fold(m)).collect();
			let stale = fence.forget_keys(|key| !members.contains(&fold(key)));
			if stale > 0 {
				log(format_args!("分区「{}」清掉 {stale} 条已不在分区里的图标的顺序、置顶和格子记录", fence.title));
				changed = true;
			}
		}
		// 已经移出的不再等。
		self.0 = waiting;
		changed
	}

	/// 还有等着移出的，最早什么时候到点。
	pub fn due(&self) -> Option<f64> {
		self.0.values().map(|since| since + GRACE + 0.1).reduce(f64::min)
	}
}

/// 只处理父目录已经不是桌面文件夹的成员，仍在桌面文件夹里却找不到的是被删掉了。
fn remap(fences: &mut [FenceSettings], snapshot: &Snapshot, desktops: &[PathBuf], exists: &impl Fn(&Path) -> bool) -> bool {
	let taken = fenced(fences);
	let name = |key: &str| Path::new(key).file_name().map(|n| fold(&n.to_string_lossy()));
	// 同名的有好几个时说不准是哪个，不动。
	let mut by_name: HashMap<String, Option<&str>> = HashMap::new();
	for entry in snapshot.items.iter().filter(|e| e.file && !taken.contains(&fold(&e.key))) {
		if let Some(name) = name(&entry.key) {
			by_name.entry(name).and_modify(|found| *found = None).or_insert(Some(&entry.key));
		}
	}
	let mut changed = false;
	for fence in fences.iter_mut().filter(|f| !f.is_portal) {
		for index in 0..fence.members.len() {
			let member = fence.members[index].clone();
			let path = Path::new(&member);
			let Some(parent) = path.parent().filter(|_| path.is_absolute()) else {
				continue;
			};
			let on_desktop = desktops.iter().any(|d| same(&d.to_string_lossy(), &parent.to_string_lossy()));
			if on_desktop || snapshot.find(&member).is_some() || exists(path) {
				continue;
			}
			if let Some(moved) = name(&member).and_then(|n| by_name.remove(&n)).flatten() {
				fence.members[index] = moved.to_owned();
				fence.rename_key(&member, moved);
				changed = true;
			}
		}
	}
	changed
}

#[cfg(test)]
mod tests {
	use super::super::layout::Entry;
	use super::*;
	use crate::model::Point;
	use crate::settings::FreeCell;

	fn fence(portal: bool, members: &[&str]) -> FenceSettings {
		FenceSettings { is_portal: portal, members: members.iter().map(|m| (*m).to_owned()).collect(), ..Default::default() }
	}

	fn keys(list: &[&str]) -> Vec<String> {
		list.iter().map(|k| (*k).to_owned()).collect()
	}

	fn snapshot(list: &[&str]) -> Snapshot {
		let entry = |key: &&str| Entry { key: (*key).to_owned(), name: String::new(), file: true, folder: false, at: Point { x: 0, y: 0 }, icon: None, can_rename: true, can_delete: true, hidden: false, disk: None };
		Snapshot { items: list.iter().map(entry).collect(), ..Default::default() }
	}

	#[test]
	fn an_icon_belongs_to_one_fence() {
		let mut fences = [fence(false, &["C:\\D\\a.txt", "C:\\D\\b.txt"]), fence(false, &["C:\\D\\c.txt"]), fence(true, &[])];
		fences[0].custom_order = keys(&["C:\\D\\a.txt"]);
		fences[0].pinned = keys(&["c:\\d\\A.TXT"]);
		assign(&mut fences, Some(1), &keys(&["c:\\d\\A.txt", "C:\\D\\c.txt"]));
		assert_eq!(fences[0].members, keys(&["C:\\D\\b.txt"]));
		assert!(fences[0].custom_order.is_empty() && fences[0].pinned.is_empty());
		assert_eq!(fences[1].members, keys(&["C:\\D\\c.txt", "c:\\d\\A.txt"]));
		assign(&mut fences, None, &keys(&["C:\\D\\B.txt"]));
		assert!(fences[0].members.is_empty());
		assert_eq!(fenced(&fences).len(), 2);
	}

	#[test]
	fn renaming_keeps_the_fence() {
		let mut fences = [fence(false, &["C:\\D\\a.txt", "C:\\D\\b.txt"])];
		fences[0].custom_order = keys(&["C:\\D\\b.txt", "C:\\D\\a.txt"]);
		assert!(rename(&mut fences, "c:\\d\\a.txt", "C:\\D\\新.txt"));
		assert_eq!(fences[0].members, keys(&["C:\\D\\新.txt", "C:\\D\\b.txt"]));
		assert_eq!(fences[0].custom_order, keys(&["C:\\D\\b.txt", "C:\\D\\新.txt"]));
		assert!(!rename(&mut fences, "C:\\D\\没有.txt", "C:\\D\\x.txt"));
	}

	#[test]
	fn missing_files_leave_after_a_while() {
		let mut fences = [fence(false, &["C:\\D\\a.txt", "C:\\D\\b.txt", "::{20D04FE0-3AEA-1069-A2D8-08002B30309D}", "C:\\D\\在.txt"])];
		let desktops = [PathBuf::from("C:\\D")];
		let mut missing = Missing::default();
		let exists = |path: &Path| path.ends_with("在.txt") || path == Path::new("C:\\D");
		let shown = snapshot(&["C:\\D\\a.txt"]);
		assert!(!missing.tidy(&mut fences, &shown, &desktops, 0.0, exists));
		assert!(missing.due().is_some());
		// 中间又出现过，重新计时。
		assert!(!missing.tidy(&mut fences, &snapshot(&["C:\\D\\a.txt", "C:\\D\\B.txt"]), &desktops, 8.0, exists));
		assert!(!missing.tidy(&mut fences, &shown, &desktops, 12.0, exists));
		assert!(missing.tidy(&mut fences, &shown, &desktops, 23.0, exists));
		assert_eq!(fences[0].members.len(), 3);
	}

	/// 删掉的文件让出自由摆放的格子，以前的版本留下的也清掉。暂时读不到的都留着。
	#[test]
	fn cells_go_with_their_members() {
		let cell = |key: &str| FreeCell { key: key.to_owned(), ..Default::default() };
		let mut fences = [fence(false, &["C:\\D\\删了.txt", "C:\\D\\在.txt", "C:\\D\\藏着.txt", "E:\\拔掉的\\b.txt"]), fence(true, &[])];
		fences[0].free_cells = ["C:\\D\\残留.txt", "c:\\d\\删了.TXT", "C:\\D\\在.txt", "C:\\D\\藏着.txt", "E:\\拔掉的\\b.txt"].map(cell).into();
		// 映射分区记的是文件名，由列文件夹的那边清。
		fences[1].free_cells = vec![cell("x.txt")];
		// 顺序和置顶也一样。
		(fences[0].custom_order, fences[0].pinned) = (keys(&["C:\\D\\残留.txt", "C:\\D\\在.txt"]), keys(&["C:\\D\\残留.txt"]));
		let left = |fences: &[FenceSettings]| fences[0].free_cells.iter().map(|c| c.key.clone()).collect::<Vec<_>>();
		let (desktops, shown) = ([PathBuf::from("C:\\D")], snapshot(&["C:\\D\\在.txt"]));
		let exists = |path: &Path| path == Path::new("C:\\D") || path.ends_with("藏着.txt");
		let mut missing = Missing::default();
		// 记录里没有这个成员的马上清，刚消失的先等一阵。
		assert!(missing.tidy(&mut fences, &shown, &desktops, 0.0, exists));
		assert_eq!(left(&fences), keys(&["c:\\d\\删了.TXT", "C:\\D\\在.txt", "C:\\D\\藏着.txt", "E:\\拔掉的\\b.txt"]));
		assert!(!missing.tidy(&mut fences, &shown, &desktops, 5.0, exists));
		assert!(missing.tidy(&mut fences, &shown, &desktops, 11.0, exists));
		assert_eq!(left(&fences), keys(&["C:\\D\\在.txt", "C:\\D\\藏着.txt", "E:\\拔掉的\\b.txt"]));
		assert_eq!((fences[0].members.len(), fences[1].free_cells.len(), missing.due()), (3, 1, None));
		assert_eq!((fences[0].custom_order.len(), fences[0].pinned.len()), (1, 0));
	}

	#[test]
	fn members_follow_a_moved_desktop() {
		let mut fences = [fence(false, &["C:\\旧\\a.txt", "C:\\旧\\两个.txt", "C:\\新\\删了.txt"])];
		let shown = snapshot(&["C:\\新\\A.txt", "C:\\新\\两个.txt", "C:\\公共\\两个.txt"]);
		let desktops = [PathBuf::from("C:\\新"), PathBuf::from("C:\\公共")];
		assert!(Missing::default().tidy(&mut fences, &shown, &desktops, 0.0, |_| false));
		assert_eq!(fences[0].members, keys(&["C:\\新\\A.txt", "C:\\旧\\两个.txt", "C:\\新\\删了.txt"]));
	}
}
