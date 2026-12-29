//! 停下来一阵子以后，把画画时攒下的内存还给系统，并往日志里记占了多少。
//!
//! 只还马上能重建的：画玻璃的草稿，和进程堆里空着的部分。

use super::*;
use windows::Win32::System::Memory::{HeapOptimizeResources, HeapSetInformation};

/// 最后一次变化以后等多久。
const PAUSE: f64 = 5.0;

/// 启动这么久以后记一次内存，那时加载和动画都结束了，和 WPF 版一样。之后最多一小时一次，借着别的事醒来时记，不专门醒来。
const FIRST_NOTE: f64 = 60.0;
const NEXT_NOTE: f64 = 3600.0;

/// 上一次看的时候提交过几次、收到几条结果，和到点收拾的时刻。
#[derive(Default)]
pub(super) struct Rest {
	seen: (u64, usize),
	due: Option<f64>,
	/// 到这时收拾一次画玻璃的中间画面，不管停没停下来。
	tidy: f64,
	/// 收拾过几次，检查用。
	pub times: usize,
	/// 上一次记内存的时刻。
	noted: Option<f64>,
}

impl App {
	/// 一直没有动静就收拾一次。返回下次看的时刻，收拾过以后不再醒来。
	pub(super) fn tend_rest(&mut self) -> Result<Option<f64>> {
		// 动态壁纸播着时一直在画，等不到停下来。
		if now() >= self.rest.tidy {
			self.rest.tidy = now() + PAUSE;
			self.gpu.tidy_resized();
		}
		let seen = (self.commits, self.received);
		if seen != self.rest.seen || self.animating() || self.flying() {
			self.rest.seen = seen;
			self.rest.due = Some(now() + PAUSE);
		}
		if self.rest.due.is_none_or(|t| now() < t) {
			return Ok(self.rest.due);
		}
		self.rest.due = None;
		self.rest.times += 1;
		// 每个显示器都要放，不能碰到第一个就停。
		let released = self.screens.iter_mut().map(Screen::release_scratch).fold(false, |a, b| a | b);
		if self.gpu.release_resized() | released {
			self.gpu.reclaim()?;
		}
		shrink_heaps();
		Ok(None)
	}

	/// 启动满一分钟记一次内存，之后隔一小时以上再记。返回下次看的时刻。
	pub(super) fn tend_memory(&mut self) -> Option<f64> {
		self.desk.as_ref()?;
		let first = self.rest.noted.is_none();
		let left = self.rest.noted.map_or(FIRST_NOTE - process_age(), |t| t + NEXT_NOTE - now());
		if left > 0.0 || self.animating() || self.flying() {
			return first.then(|| now() + left.max(1.0));
		}
		self.note_memory();
		None
	}

	fn note_memory(&mut self) {
		self.rest.noted = Some(now());
		let mut memory = Memory::sample();
		(memory.video, memory.shared_video) = self.gpu.video_memory();
		let fences = self.screens.iter().map(|s| s.fences.len()).sum::<usize>();
		log(format_args!("内存：{memory}，分区 {fences} 个，{}", if self.drawable { "硬件渲染" } else { "软件渲染" }));
	}
}

/// 让进程里所有的堆把空着的部分还给系统，不到 1 毫秒。
fn shrink_heaps() {
	// HEAP_OPTIMIZE_RESOURCES_INFORMATION：版本 1，没有标志。
	let options = [1u32, 0];
	if let Err(error) = unsafe { HeapSetInformation(None, HeapOptimizeResources, Some((&raw const options).cast()), size_of_val(&options)) } {
		log(format_args!("整理内存失败：{error}"));
	}
}
