//! Windows 10 上判断壁纸层撤走以后要不要让桌面重画背景（#42）。只做判断，不碰窗口，也不计时，时刻都由调用方传进来。
//!
//! 系统换壁纸、切换主题时会铺出画壁纸的窗口，把图标视图从 `Progman` 搬进一个 `WorkerW`。它们全撤走以后，只剩这个 `WorkerW` 盖着 `Progman`，
//! 壁纸画在 `Progman` 上，被它挡住，它自己又没有重画。图标列表藏着时，整个桌面就是黑的，直到图标视图搬回 `Progman`。
//!
//! 壁纸层存在了多久和黑不黑没有关系：反馈者的日志里是 38 到 102 毫秒，开着淡入时约 1.3 秒，切回主题时撤走的那一层已经铺了 20 秒（虚拟机实测）。
//! 所以每撤走一层就看一次最后剩下什么，还有别的壁纸层在就不动，等它撤走时再看。
//!
//! 规则和正式版的 `WallpaperHandoff` 相同，用同一份样本核对。正式版平时就从屏幕上取点排查变黑，看到全黑时也试一次，这边没有取点，不做这一步。

/// 桌面那一组顶层窗口里的一个：`Progman`，或者资源管理器的 `WorkerW`。只收看得见的。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Layer {
	pub progman: bool,
	/// 装着图标视图。
	pub icons: bool,
	/// 盖住全部显示器。
	pub full: bool,
}

/// 看了一次桌面以后怎么办。
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Action {
	/// 没到时间，或者没有壁纸层撤走过。
	None,
	/// 锁着屏，解锁以后再看。
	Locked,
	/// 剩下的不是要重画的布局，不用管。
	Covered,
	/// 刚重画过，晚一点再看。
	Later,
	/// 让图标视图重画背景。
	Repaint,
}

/// 时刻都是毫秒。用整数，推迟到的那一刻和现在比才不会差一点点。
pub struct Handoff {
	due: i64,
	locked: bool,
	repainted: i64,
}

impl Handoff {
	pub const NEVER: i64 = i64::MAX;
	/// 最后一层撤走以后等这么久再看。撤走的那一刻就黑了，所以不能等太久。切换主题时常驻的那层先撤走，6 到 17 毫秒后换上新的，
	/// 几层也往往相差十几毫秒撤走（虚拟机实测），等过这一阵就行。
	const SETTLE: i64 = 100;
	/// 两次重画至少隔这么久，不到时间的推迟，不丢掉。
	const INTERVAL: i64 = 1000;

	pub fn new() -> Self {
		Self { due: Self::NEVER, locked: false, repainted: -Self::INTERVAL }
	}

	/// 什么时候要看一次桌面，不用看时是 [`Self::NEVER`]。
	pub fn due(&self) -> i64 {
		self.due
	}

	/// 有一个鼠标能穿过的 `WorkerW` 撤走了（隐藏或者销毁）。
	pub fn layer_gone(&mut self, now: i64) {
		self.due = now + Self::SETTLE;
	}

	/// 解锁或者重新连上了。锁屏时撤走的，这时才看得到黑。
	pub fn unlocked(&mut self, now: i64) {
		if std::mem::take(&mut self.locked) {
			self.due = now + Self::SETTLE;
		}
	}

	/// 资源管理器换了进程，以前的都不算数。
	pub fn cancel(&mut self) {
		(self.locked, self.due) = (false, Self::NEVER);
	}

	/// 到时间了，看一次。返回 [`Action::Repaint`] 时由调用方去做，做成了再调 [`Self::repainted`]。
	///
	/// `locked` 是锁着屏，或者会话断开了。`desktop` 是现在看得见的桌面窗口，从上到下排。
	pub fn check(&mut self, now: i64, locked: bool, desktop: &[Layer]) -> Action {
		if now < self.due {
			return Action::None;
		}
		self.due = Self::NEVER;
		if locked {
			self.locked = true;
			return Action::Locked;
		}
		if !is_bare(desktop) {
			return Action::Covered;
		}
		if now - self.repainted < Self::INTERVAL {
			self.due = self.repainted + Self::INTERVAL;
			return Action::Later;
		}
		Action::Repaint
	}

	pub fn repainted(&mut self, now: i64) {
		self.repainted = now;
	}
}

/// 壁纸层都撤走了，只剩装着图标视图的 `WorkerW` 盖在 `Progman` 上面。
///
/// 铺满屏幕的 `WorkerW` 只要还有别的就不算：动态壁纸、幻灯片放映的常驻层在它下面，搬图标视图的半路上旧的那个也还没藏起来。
fn is_bare(desktop: &[Layer]) -> bool {
	let (mut host, mut progman) = (false, false);
	for layer in desktop {
		if layer.progman {
			// 图标视图在 Progman 里，或者 Progman 在上面，都没有被挡住。
			if layer.icons || !host {
				return false;
			}
			progman = true;
		} else if layer.icons {
			if host || !layer.full {
				return false;
			}
			host = true;
		} else if layer.full {
			return false;
		}
	}
	host && progman
}

#[cfg(test)]
mod tests {
	use super::*;

	/// 和正式版的 `tools/Win10DesktopProbe/samples.txt` 是同一份，写法见文件开头。
	const SAMPLES: &str = include_str!("../../fixtures/wallpaper-handoff.txt");
	/// 从 100 秒起算，不挨着限频的初值。
	const START: i64 = 100_000;

	enum Step {
		Desktop(Vec<(Layer, bool, String)>),
		Lock,
		Unlock,
	}

	fn number(text: &str, n: &str) -> i64 {
		if text == "N" { n } else { text }.parse().unwrap_or_else(|_| panic!("样本写错了：{text}"))
	}

	/// 一个窗口：是什么样的，鼠标能不能穿过，样式的原文。
	fn layer(text: &str) -> (Layer, bool, String) {
		let (text, full) = text.strip_suffix(" 小").map_or((text, true), |rest| (rest, false));
		let (class, style) = text.split_once(' ').unwrap_or_else(|| panic!("样本写错了：{text}"));
		let (class, icons) = class.strip_suffix("[图标]").map_or((class, false), |rest| (rest, true));
		assert!(matches!(class, "Progman" | "WorkerW"), "样本写错了：{text}");
		let through = i64::from_str_radix(style, 16).expect("样式是十六进制") & 0x20 != 0;
		(Layer { progman: class == "Progman", icons, full }, through, style.to_owned())
	}

	fn step(line: &str, n: &str) -> (i64, Step) {
		let (at, rest) = line.split_once(' ').unwrap_or((line, ""));
		let what = match rest {
			"锁屏" => Step::Lock,
			"解锁" => Step::Unlock,
			"" => Step::Desktop(Vec::new()),
			_ => Step::Desktop(rest.split(" > ").map(layer).collect()),
		};
		(START + number(at, n), what)
	}

	/// 和助手里一样，定的时间到了才看，看的是那时的桌面。返回重画的时刻。
	fn replay(steps: Vec<(i64, Step)>) -> Vec<i64> {
		let (mut handoff, mut desktop, mut locked) = (Handoff::new(), None::<Vec<(Layer, bool, String)>>, false);
		let mut repaints = Vec::new();
		for (now, step) in steps.into_iter().map(|(at, step)| (at, Some(step))).chain([(Handoff::NEVER, None)]) {
			while handoff.due() < now {
				let (time, layers) = (handoff.due(), desktop.iter().flatten().map(|l| l.0).collect::<Vec<_>>());
				if handoff.check(time, locked, &layers) == Action::Repaint {
					handoff.repainted(time);
					repaints.push(time - START);
				}
			}
			match step {
				Some(Step::Lock) => locked = true,
				Some(Step::Unlock) => {
					locked = false;
					handoff.unlocked(now);
				}
				Some(Step::Desktop(next)) => {
					let many = |all: &[(Layer, bool, String)], style: &str| all.iter().filter(|l| l.1 && l.2 == style).count();
					let gone = desktop.iter().flatten().any(|l| l.1 && many(&next, &l.2) < many(desktop.as_deref().unwrap_or_default(), &l.2));
					desktop = Some(next);
					if gone {
						handoff.layer_gone(now);
					}
				}
				None => {}
			}
		}
		repaints
	}

	/// 逐条核对，返回核对了几条、跳过了几条。
	fn run(samples: &str) -> (usize, usize) {
		let (mut checked, mut skipped) = (0, 0);
		for block in samples.replace('\r', "").split("\n== ").skip(1) {
			let mut lines: Vec<&str> = block.lines().filter(|l| !l.starts_with('#') && !l.trim().is_empty()).collect();
			let (name, expected) = (lines.remove(0), lines.remove(0));
			let numbers: Vec<&str> = match lines[0].strip_prefix("N = ") {
				Some(list) => {
					lines.remove(0);
					list.split(", ").collect()
				}
				None => vec![""],
			};
			// 从屏幕上看到全黑是正式版的兜底，这边没有这一步。
			if lines.iter().any(|l| l.ends_with(" 全黑")) {
				skipped += 1;
				continue;
			}
			for n in numbers {
				let wanted: Vec<i64> = expected.strip_prefix("重画 ").map_or(Vec::new(), |times| times.split(' ').map(|t| t.split('+').map(|part| number(part, n)).sum()).collect());
				assert_eq!(replay(lines.iter().map(|l| step(l, n)).collect()), wanted, "{name} {n}");
				checked += 1;
			}
		}
		(checked, skipped)
	}

	#[test]
	fn agrees_with_the_classic_version_on_recorded_desktops() {
		let (checked, skipped) = run(SAMPLES);
		println!("核对了 {checked} 条，{skipped} 条要从屏幕上看，跳过");
		assert!(checked > 50);
		// 另外生成的样本，期望由正式版的代码算出来。平时没有。
		if let Some(more) = std::env::var_os("PARTITA_HANDOFF_SAMPLES") {
			println!("另外核对了 {} 条", run(&std::fs::read_to_string(more).unwrap()).0);
		}
	}

	#[test]
	fn forgets_everything_when_explorer_restarts() {
		let bare = [Layer { progman: false, icons: true, full: true }, Layer { progman: true, icons: false, full: true }];
		let mut handoff = Handoff::new();
		handoff.layer_gone(0);
		handoff.cancel();
		assert_eq!(handoff.due(), Handoff::NEVER);
		// 锁着屏时重启过，解锁以后也不用看。
		handoff.layer_gone(0);
		assert_eq!(handoff.check(100, true, &bare), Action::Locked);
		handoff.cancel();
		handoff.unlocked(5000);
		assert_eq!(handoff.due(), Handoff::NEVER);
		// 没到时间不看，重画没做成的不算数，下一次照样重画。
		handoff.layer_gone(6000);
		assert_eq!(handoff.check(6099, false, &bare), Action::None);
		assert_eq!(handoff.check(6100, false, &bare), Action::Repaint);
		handoff.layer_gone(6200);
		assert_eq!(handoff.check(6300, false, &bare), Action::Repaint);
	}
}
