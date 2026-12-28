//! 调节图标大小和间距：打开对话框，在分区上预览，用上或者恢复原样。窗口在 [`crate::panel`] 里。

use super::panels::Aim;
use super::*;
use crate::panel::{Sent, Which};
use crate::settings::icons::{IconLayout, IconOptions, IconTrial};

/// 开始预览以前各个标签滚到了哪里，按标签编号记。
#[derive(Debug, Default)]
pub(super) struct Preview {
	pub(super) trial: Option<IconTrial>,
	scrolls: Vec<(usize, i32)>,
}

impl App {
	/// 调一个标签的大小和间距，空的是全局的。`quiet` 是从设置窗口打开的。只开一个，换成调别的就当取消了前一个。
	pub(super) fn open_icons(&mut self, number: Option<usize>) {
		if let Some(panel) = self.panels.iter().find(|p| p.aim == Aim::Icons(number)) {
			return panel.say(Sent::Open(None));
		}
		self.close_icons(|_| true);
		let Some(desk) = &self.desk else {
			return;
		};
		let standard = desk.settings.icon_layout();
		let options = match number {
			None => standard.options(),
			Some(number) => match self.settings_of(number) {
				Some(own) => own.icon_options(),
				None => return,
			},
		};
		self.open_panel(Aim::Icons(number), Which::Icons { options, standard, local: number.is_some() });
	}

	/// 关掉对话框，按取消处理。`wanted` 看它在调哪个标签的，空的是全局的。
	pub(super) fn close_icons(&mut self, wanted: impl Fn(Option<usize>) -> bool) {
		self.close_panels(|aim| matches!(aim, Aim::Icons(number) if wanted(number)));
	}

	/// 在分区上看看这样的大小和间距。只重新排版，图标还用原来取到的，免得拖过每个大小都去取一遍。
	pub(super) fn try_icons(&mut self, number: Option<usize>, options: IconOptions) {
		let id = number.and_then(|n| self.settings_of(n)).map(|own| own.id.clone());
		if number.is_some() && id.is_none() {
			return;
		}
		if self.icons.trial.is_none() {
			self.icons.scrolls = self.screens.iter().flat_map(|s| &s.fences).flat_map(|f| &f.tabs).map(|t| (t.number, t.scroll)).collect();
		}
		let trial = Some(IconTrial { id, options });
		if self.icons.trial != trial {
			self.icons.trial = trial;
			self.restyle();
		}
	}

	/// 不看了，回到原来的样子，也滚回原来的地方。
	pub(super) fn drop_icons(&mut self) {
		if self.icons.trial.take().is_none() {
			return;
		}
		self.restyle();
		for (number, scroll) in std::mem::take(&mut self.icons.scrolls) {
			let Some((screen, fence, tab)) = self.find_tab(number) else {
				continue;
			};
			let s = &mut self.screens[screen];
			let f = &mut s.fences[fence];
			if f.tabs[tab].scroll != scroll {
				f.tabs[tab].scroll = if f.active == tab { scroll.min(f.frame(&s.metrics).max_scroll(&f.flow)) } else { scroll };
				s.mark_content(fence, None);
				self.dirty = true;
			}
		}
	}

	/// 用户点了确定。
	pub(super) fn apply_icons(&mut self, number: Option<usize>, options: IconOptions) {
		self.icons = Preview::default();
		match number {
			Some(number) => self.change_settings(number, false, |own| own.set_icon_options(options)),
			None => {
				if let Some(desk) = &mut self.desk {
					desk.settings.set_icon_layout(options.resolve(IconLayout::DEFAULT));
					desk.save_soon();
				}
			}
		}
		log(format_args!("{}的图标大小和间距改成 {options:?}", if number.is_some() { "分区" } else { "默认" }));
		self.restyle();
	}
}
