//! 显卡设备丢了以后重新建一遍画面。
//!
//! 驱动更新、驱动重置和拔掉显卡都会让设备丢掉，在它上面建的纹理、图标和合成画面全都不能再用。
//! 分区的位置、内容和设置都在内存里，换一个新设备照着重画就行，图标重新取。

use super::desk::tab_of;
use super::displays::seat;
use super::*;
use crate::badges::Stale;
use crate::desktop::agent::Command as Ask;
use crate::desktop::layout::nearest;
use crate::gpu::{Removal, is_lost};

/// 建不出新设备时隔多久再试，单位秒。驱动正在安装时要等一阵子。
const RETRY: f64 = 0.5;
/// 试这么多次还不行，就先用系统自带的软件渲染。
const TRIES: u32 = 20;
/// 这么久以内丢了 [`OFTEN`] 次，说明显卡一直不稳，不再用它。
const WHILE: f64 = 60.0;
const OFTEN: usize = 4;
/// 临时用着软件渲染时，隔多久看一次显卡能用了没有。
const LOOK_AGAIN: f64 = 60.0;

/// 重建设备要用到的，和现在丢没丢。
#[derive(Default)]
pub(super) struct Loss {
	pub(super) options: DeviceOptions,
	/// 动态壁纸两帧最少隔多久，启动时指定的。
	pub(super) interval: Option<Duration>,
	/// 设备一丢就叫醒消息循环。
	pub(super) watch: Option<Removal>,
	down: Option<Down>,
	/// 临时用着软件渲染，到这个时刻再看显卡能用了没有。
	pub(super) again: Option<f64>,
	/// 最近几次丢掉的时刻。
	pub(super) times: Vec<f64>,
	/// 建窗口的途中设备又丢了，还没放上去的分区，和按哪些显示器分的。
	pub(super) spare: Option<(Vec<Monitor>, Vec<Vec<Plan>>)>,
	/// 重建过几次。
	pub(super) revived: u32,
	/// 自动检查：当作设备已经丢了，下一次提交时出错，和接下来几次都建不出新的。
	pub(super) pretend: bool,
	pub(super) fail: bool,
	pub(super) refuse: u32,
}

/// 还没有新设备可用。
struct Down {
	since: f64,
	next: f64,
	tries: u32,
}

impl Loss {
	pub(super) fn new(options: DeviceOptions, interval: Option<Duration>, device: &ID3D11Device) -> Self {
		Self { watch: Removal::watch(device), options, interval, ..Default::default() }
	}

	pub(super) const fn is_down(&self) -> bool {
		self.down.is_some()
	}
}

impl App {
	/// 出了错。是设备丢了就准备重建，别的错误照样交出去。
	pub(super) fn survive(&mut self, error: Error) -> Result<()> {
		if self.loss.is_down() {
			return Ok(());
		}
		if !is_lost(&error) && self.gpu.removed().is_none() {
			return Err(error);
		}
		// 软件渲染不会丢，一直这样就是别的地方有问题。
		if self.loss.options.warp && self.loss.times.len() >= OFTEN {
			return Err(error);
		}
		self.lose(&error.to_string());
		Ok(())
	}

	/// 设备丢了就重建。返回还要等到什么时候，等的时候什么都画不了。
	pub(super) fn tend_loss(&mut self) -> Option<f64> {
		if !self.loss.is_down()
			&& let Some(error) = self.gpu.removed().or_else(|| self.loss.pretend.then(|| Error::from_hresult(DXGI_ERROR_DEVICE_REMOVED)))
		{
			self.lose(&error.to_string());
		}
		let down = self.loss.down.as_ref()?;
		if now() < down.next {
			return Some(down.next);
		}
		let tries = down.tries;
		match self.revive(tries >= TRIES) {
			Ok(()) => {
				let down = self.loss.down.take().expect("刚看过有");
				self.loss.revived += 1;
				log(format_args!("显卡设备重建好了，用了 {:.0} 毫秒，试了 {} 次，{}", (now() - down.since) * 1000.0, tries + 1, if self.loss.options.warp { "软件渲染" } else { "硬件渲染" }));
				None
			}
			Err(error) => {
				if tries == 0 {
					log(format_args!("建不出新的显卡设备，隔一会儿再试：{error}"));
				}
				let next = now() + RETRY;
				if let Some(down) = &mut self.loss.down {
					(down.next, down.tries) = (next, tries + 1);
				}
				Some(next)
			}
		}
	}

	/// 临时用着软件渲染时，显卡能用了就换回去。返回下次再看的时刻。
	pub(super) fn tend_fallback(&mut self) -> Option<f64> {
		let at = self.loss.again?;
		if now() >= at {
			let options = DeviceOptions { warp: false, ..self.loss.options.clone() };
			self.loss.again = create_device(&options).is_err().then(|| now() + LOOK_AGAIN);
			if self.loss.again.is_none() {
				self.loss.options.warp = false;
				self.lose("显卡又能用了，换回硬件渲染");
			}
		}
		self.loss.again
	}

	/// 显示器变了，可能是换了显卡。更新驱动时系统会临时用软件的顶着，驱动装好以后也要换回来。
	pub(super) fn follow_adapter(&mut self) {
		if !self.loss.options.warp && self.gpu.outdated() {
			self.lose("系统换了显卡");
		}
	}

	/// 收拾好手上正在做的，等着重建。
	fn lose(&mut self, why: &str) {
		let at = now();
		self.loss.times.retain(|t| at - t < WHILE);
		self.loss.times.push(at);
		log(format_args!("要重建显卡设备：{why}"));
		if self.loss.times.len() >= OFTEN && !self.loss.options.warp {
			log(format_args!("一分钟里丢了 {OFTEN} 次，改用软件渲染"));
			self.loss.options.warp = true;
		}
		self.loss.pretend = false;
		self.loss.watch = None;
		self.loss.down = Some(Down { since: at, next: at, tries: 0 });
		// 和重新摆放时一样，窗口要重建。下面这些都可能还要画一下，画不成不要紧。
		self.end_peek(true);
		self.leave_field();
		if let Err(error) = self.release(None) {
			log(format_args!("设备丢了以后松开鼠标：{error}"));
		}
		self.forget_pointer();
		self.ground();
		// 取景用的也是这个设备。
		self.live = None;
		self.drop_aloft();
		self.dirty = false;
	}

	/// 建新的设备，照现在的样子重画一遍。`software` 是先用软件渲染。
	fn revive(&mut self, software: bool) -> Result<()> {
		if let Some(left) = self.loss.refuse.checked_sub(1) {
			self.loss.refuse = left;
			return Err(Error::from_hresult(DXGI_ERROR_DEVICE_REMOVED));
		}
		let options = DeviceOptions { warp: self.loss.options.warp || software, ..self.loss.options.clone() };
		let (device, context) = create_device(&options)?;
		let mut gpu = Gpu::new(device, context, &options)?;
		gpu.quality = self.gpu.quality;
		let monitors = self.loss.spare.as_ref().map_or_else(|| self.monitors(), |s| s.0.clone());
		let mut painter = Painter::new(&gpu, &monitors.iter().map(|m| m.scale).collect::<Vec<_>>(), Faces::plain(&self.ambience.font))?;
		if self.watcher.is_none() {
			// 演示内容的图标不是取来的，照原来的次序再放一遍。
			let wic: IWICImagingFactory = unsafe { CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)? };
			let count = self.tabs().flat_map(Tab::all).filter_map(|i| i.icon).max().map_or(0, |last| last + 1);
			(0..count).try_for_each(|i| painter.add_stock_icon(&wic, i).map(drop))?;
		}
		let live = live::watch(self.source, self.loss.interval, &gpu.device, monitors.iter().map(|m| m.area).reduce(Rect::union).unwrap_or_default())?;
		self.loss.watch = Removal::watch(&gpu.device);
		(self.gpu, self.painter, self.live) = (gpu, painter, live);
		self.drawable = !options.warp;
		self.loss.again = (options.warp && !self.loss.options.warp).then(|| now() + LOOK_AGAIN);
		self.loss.options.warp = options.warp;
		self.look_at = 0.0;
		for screen in &mut self.screens {
			screen.show_live(None);
		}
		if let Some(desk) = &mut self.desk {
			desk.icons.clear();
			desk.asked.clear();
		}
		self.renew_theme();
		let mut plans = self.loss.spare.take().map_or_else(|| self.take_plans(&monitors), |s| s.1);
		if self.watcher.is_some() {
			plans.iter_mut().flatten().flat_map(|p| &mut p.tabs).for_each(Tab::forget_icons);
		}
		self.mend(&mut plans, &monitors);
		self.raise(&monitors, plans)?;
		if let Some(desk) = self.desk.as_mut().filter(|d| d.relaying) {
			// 正换着缩放比例，请资源管理器重排的那一步可能没做到。
			desk.send(&Ask::Relayout);
		}
		self.restyle();
		self.renew_icons(&Stale::All);
		self.watch_portals();
		self.lay_out();
		self.update_hover();
		Ok(())
	}

	/// 正新建、合并或者删除分区的时候丢了设备，画面上的可能少一个或者多一个，按配置对齐。
	fn mend(&mut self, plans: &mut [Vec<Plan>], monitors: &[Monitor]) {
		let Some(desk) = &self.desk else {
			return;
		};
		let known = |t: &Tab| desk.settings.fence(&t.group.id).is_some();
		for own in plans.iter_mut() {
			for plan in own.iter_mut().filter(|p| !p.tabs.iter().all(known)) {
				let active = plan.tabs[plan.active].number;
				plan.tabs.retain(known);
				plan.active = plan.tabs.iter().position(|t| t.number == active).unwrap_or(0);
			}
			own.retain(|p| !p.tabs.is_empty());
		}
		let shown: HashSet<String> = plans.iter().flatten().flat_map(|p| &p.tabs).map(|t| t.group.id.clone()).collect();
		for fence in desk.settings.fences.iter().filter(|f| !shown.contains(&f.id)) {
			log(format_args!("分区「{}」没有放好，按配置补上", fence.title));
			let tab = tab_of(&desk.theme, &desk.settings, fence, self.numbers);
			self.numbers += 1;
			let mut plan = Plan { tabs: vec![tab], active: 0, bounds: fence.bounds(), rolled_up: fence.rolled_up, locked: fence.locked };
			let near = nearest(monitors, plan.bounds.middle()).map_or(1.0, |m| m.scale);
			let (screen, bounds) = seat(plan.bounds, plan.settled(&Metrics::new(near)), monitors);
			plan.bounds = bounds;
			plans[screen].push(plan);
		}
	}
}
