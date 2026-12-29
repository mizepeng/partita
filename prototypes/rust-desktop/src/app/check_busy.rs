//! 在隔离桌面上检查电脑很忙的时候：处理器被别的程序占满，图标和菜单也要很快出来。
//!
//! 只占一个核：主程序和它启动的子进程都绑在这个核上，再用两个线程把它占满。

use std::sync::atomic::AtomicBool;

use windows::Win32::System::Threading::{GetCurrentProcess, GetProcessAffinityMask, SetProcessAffinityMask};

use super::check::*;
use super::check_commands::{choose, empty};
use super::check_fences::*;
use super::check_lost::everything;
use super::*;

/// 还要接着占。
static BURNING: AtomicBool = AtomicBool::new(true);

/// 桌面上另外放这么多个图标不一样的文件，取图标才要花一阵子。
const EXTRA: usize = 40;

pub fn prepare_busy(root: &Path) -> Result<Takeover> {
	let takeover = prepare_with(root, false, |_| {})?;
	let portal = root.join("映射");
	(0..EXTRA).try_for_each(|i| std::fs::write(portal.join(format!("忙 {i}.忙{i}")), "")).map_err(failed)?;
	unsafe {
		let (mut own, mut all) = (0, 0);
		GetProcessAffinityMask(GetCurrentProcess(), &mut own, &mut all)?;
		// 用最后一个核。前面的几个核上系统自己的事多。
		SetProcessAffinityMask(GetCurrentProcess(), 1 << own.ilog2())?;
	}
	for _ in 0..2 {
		std::thread::spawn(|| {
			while BURNING.load(Ordering::Relaxed) {
				std::hint::spin_loop();
			}
		});
	}
	Ok(takeover)
}

pub fn busy() -> VecDeque<Step> {
	let check = Step::Check;
	let act = Step::Do;
	vec![
		check("列出文件，图标都取到", |a| names(a, "映射").len() == 4 + EXTRA && everything(a) && !a.loading(), 20.0),
		act("新建一个文件", |a| std::fs::write(desk(a).store_folder().with_file_name("映射").join("新来的.新来的"), "").map_err(failed)),
		check("很快列出来，图标也有", |a| has(a, "映射", "新来的.新来的") && everything(a), 6.0),
		check("动效都做完了", |a| !a.flying() && !a.animating(), 10.0),
		act("鼠标停在分区里，提前准备菜单", |a| {
			let at = empty(a, "工作");
			send(a, WM_MOUSEMOVE, at)
		}),
		check("开始准备", |a| a.ready_menu.is_some(), 3.0),
		act("还没准备好就点右键", |a| {
			NOTED.set(a.finished.0 as u64);
			let at = empty(a, "工作");
			choose(a, at, "close")
		}),
		check("菜单弹出来，关得掉", |a| a.finished.0 as u64 > NOTED.get() && a.menus == 0 && a.finished.2 == 0, 8.0),
		act("不占了", |_| {
			BURNING.store(false, Ordering::Relaxed);
			Ok(())
		}),
		Step::Quit,
	]
	.into()
}
