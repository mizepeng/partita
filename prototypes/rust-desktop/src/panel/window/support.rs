//! 赞助版：导航底下的「支持作者」、「关于」页的激活卡片，和激活以后换上的那张卡片。

use super::super::parts::*;
use super::super::supporter::{Card, Links};
use super::*;
use crate::ambience::Ambience;
use crate::sponsor::{self, Fault, Refusal, Supporter};

/// 普通卡片多高，激活以后从它长起来。
const PLAIN: f32 = 82.0;

pub(super) struct Support {
	pub(super) card: Card,
	pub(super) supporter: Option<Supporter>,
	/// 激活卡片还要不要显示。刚激活时留到窗口关闭，只收起输入框。
	open: bool,
	code: String,
	/// 激活的结果，和是不是没成功。
	said: Option<(String, bool)>,
}

impl Support {
	pub(super) fn new(state: &State) -> Self {
		let supporter = sponsor::current(&state.folder, state.sandbox);
		Self { card: Card::default(), supporter, open: supporter.is_none(), code: String::new(), said: None }
	}
}

fn refused(refusal: &Refusal) -> String {
	match refusal {
		Refusal::NotSaved(reason) => t::sponsor_save_failed(reason),
		Refusal::Fault(fault) => match fault {
			Fault::Incomplete => t::sponsor_code_incomplete(),
			Fault::TooLong => t::sponsor_code_too_long(),
			Fault::Characters => t::sponsor_code_invalid_characters(),
			Fault::Invalid => t::sponsor_code_invalid(),
			Fault::Revoked => t::sponsor_code_revoked(),
		}
		.to_owned(),
	}
}

fn animations() -> bool {
	Ambience::read().animations
}

impl Window {
	/// 打开爱发电的商品页，打不开就把链接显示出来。
	fn support(&mut self) {
		if !self.open(sponsor::PAGE) {
			self.tell(t::support_author(), t::sponsor_page_open_failed(sponsor::PAGE));
		}
	}

	/// 导航底下的「支持作者」，不是一页。
	pub(super) fn support_button(&self) -> N {
		const HEART: Tone = Tone::Fixed([1.0, 0x5C as f32 / 255.0, 0x97 as f32 / 255.0, 1.0]);
		let words = row(vec![text("♥").tone(HEART).unwrapped().at(Align::Center), text(t::support_author()).unwrapped().margin(8.0, 0.0, 0.0, 0.0).at(Align::Center)]);
		let button = press(words, Self::support).back(Back::Subtle).corner(4.0).padding(12.0, 7.0, 12.0, 8.0).margin(0.0, 8.0, 16.0, 0.0);
		button.tip(t::support_author_tip()).named(t::support_author()).when(self.support.supporter.is_none())
	}

	/// 顶上的卡片。`plain` 是没有激活时的那张。
	pub(super) fn support_card(&self, plain: N, links: Links<Self>) -> N {
		let support = &self.support;
		let Some(supporter) = support.supporter else {
			return plain;
		};
		let card = support.card.view(self.icon.clone(), &Version::own().to_string(), links, supporter, PLAIN, |w: &mut Self| w.support.card.shine(animations()));
		// 刚激活时原来那张盖在上面淡出。
		let (.., before) = support.card.grown();
		stack(vec![card.at(Align::Stretch), column(vec![plain]).faint(before).when(before > 0.0)])
	}

	/// 粘贴激活码的卡片。
	pub(super) fn activation(&self) -> N {
		let support = &self.support;
		if !support.open {
			return nothing();
		}
		let input = || {
			let shown = Field { text: support.code.clone(), hint: t::activate_sponsor_placeholder().to_owned(), lines: 3, mono: true, submits: true, ..Default::default() };
			let field = field(shown, |w: &mut Self, code| {
				// 改了就收起上一次的提示，免得对着新内容显示旧的错误。
				(w.support.code, w.support.said) = (code, None);
			});
			let go = accent_button(t::activate_sponsor_button(), Self::activate).at_least(96.0, 0.0).enabled(!support.code.trim().is_empty());
			let buy = link(t::buy_sponsor_link(), Self::support).margin(16.0, 0.0, 0.0, 0.0).at(Align::Center);
			column(vec![field.entered(Self::activate).named(t::activate_sponsor_title()).margin(0.0, 10.0, 0.0, 0.0), row(vec![go, buy]).margin(0.0, 10.0, 0.0, 0.0)])
		};
		let said = support.said.as_ref().map_or_else(nothing, |(words, failed)| text(words).tone(if *failed { Tone::Critical } else { Tone::Primary }).margin(0.0, 8.0, 0.0, 0.0));
		card(column(vec![text(t::activate_sponsor_title()), hint(t::activate_sponsor_hint()), if support.supporter.is_none() { input() } else { nothing() }, said]))
	}

	fn activate(&mut self) {
		if self.support.code.trim().is_empty() || self.support.supporter.is_some() {
			return;
		}
		self.support.said = Some(match sponsor::activate(&self.state.folder, &self.support.code, self.state.sandbox) {
			Ok(supporter) => {
				(self.support.supporter, self.support.code) = (Some(supporter), String::new());
				self.support.card.grow(animations());
				self.deed(Deed::Activated);
				(t::sponsor_activated().to_owned(), false)
			}
			Err(refusal) => (refused(&refusal), true),
		});
	}

	/// 到了或者离开「关于」页。每次显示出来都从头播。
	pub(super) fn show_support(&self) {
		if self.page == Page::About {
			self.support.card.play(animations());
		} else {
			self.support.card.stop();
		}
	}

	/// 卡片正在播。
	pub(super) fn support_moving(&self) -> bool {
		self.page == Page::About && self.support.supporter.is_some() && self.support.card.moving()
	}
}
