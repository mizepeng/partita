//! 调节图标大小和间距的对话框，和 WPF 版 `Views/IconLayoutDialog.xaml(.cs)` 一样。
//!
//! 拖动时主程序拿去预览，点了确定才写进配置。

use std::any::Any;

use windows::Win32::UI::Input::KeyboardAndMouse::{VK_ESCAPE, VK_RETURN};
use windows::core::Result;

use super::dialogs::{follow, framed, sized};
use super::parts::measured;
use super::{Deed, Said, say};
use crate::settings::icons::{IconLayout, IconOptions};
use crate::text::settings as t;
use crate::text::{self, icons};
use crate::ui::window::{self, App, Options, Poster, Stroke};
use crate::ui::*;

struct Icons {
	/// 只调一个分区的，不是全局的。
	local: bool,
	options: IconOptions,
	/// 没有单独设的跟随它。
	standard: IconLayout,
}

pub fn open(options: IconOptions, standard: IconLayout, local: bool, listen: impl FnOnce(Poster)) -> Result<()> {
	window::focus_on(text::menu_icon_size());
	window::run(Icons { local, options, standard }, Options { quiet: true, ..sized(480.0) }, listen).map(|_| ())
}

/// 三项里的一项：叫什么，从多少到多少，在单独设的几项里是哪一个，在排出来的结果里是哪一个。
struct Part {
	name: &'static str,
	range: (i32, i32),
	unit: &'static str,
	own: fn(&mut IconOptions) -> &mut Option<i32>,
	value: fn(IconLayout) -> i32,
}

fn parts() -> [Part; 3] {
	[
		Part { name: text::menu_icon_size(), range: IconLayout::SIZES, unit: " DIP", own: |o| &mut o.size, value: |l| l.size },
		Part { name: icons::horizontal(), range: (0, IconLayout::WIDEST), unit: "%", own: |o| &mut o.wide, value: |l| l.wide },
		Part { name: icons::vertical(), range: (0, IconLayout::TALLEST), unit: "%", own: |o| &mut o.tall, value: |l| l.tall },
	]
}

impl Icons {
	fn change(&mut self, options: IconOptions) {
		if self.options != options {
			self.options = options;
			say(&Said::Do(Deed::Icons(options, false)));
		}
	}

	fn part(&self, part: Part) -> Node<Self> {
		let Part { name, range: (from, to), unit, own, value } = part;
		let now = value(self.options.resolve(self.standard));
		let slider = slider(f64::from(from), f64::from(to), 1.0, f64::from(now), move |w: &mut Self, (v, _)| {
			let mut options = w.options;
			// 点在原来的位置上不算单独设。
			if v as i32 != now {
				*own(&mut options) = Some(v as i32);
				w.change(options);
			}
		});
		let mut mine = self.options;
		let follows = own(&mut mine).is_none();
		let follow = check(follows, text(text::follow_global_button()), move |w: &mut Self| {
			let mut options = w.options;
			*own(&mut options) = if follows { Some(now) } else { None };
			w.change(options);
		});
		let mut head = vec![text(name).bold().fill().at(Align::Center)];
		if self.local {
			head.push(follow.named(format!("{name} · {}", text::follow_global_button())).at(Align::Center));
		}
		column(vec![row(head), measured(slider.named(name), format!("{now}{unit}"), 68.0)]).margin(0.0, 12.0, 0.0, 0.0)
	}

	fn answer(&mut self, accepted: bool) {
		if accepted {
			say(&Said::Do(Deed::Icons(self.options, true)));
		}
		window::close();
	}
}

impl App for Icons {
	fn view(&self) -> Node<Self> {
		let hint = if self.local { icons::zone_hint() } else { icons::global_hint() };
		let mut rows = vec![text(hint).margin(0.0, 0.0, 0.0, 4.0)];
		rows.extend(parts().map(|p| self.part(p)));
		rows.push(text(icons::spacing_hint()).size(12.0).faint(0.75).margin(0.0, 8.0, 0.0, 0.0));
		let reset = button(t::reset_page_button(), |w: &mut Self| {
			let options = if w.local { IconOptions::default() } else { IconLayout::DEFAULT.options() };
			w.change(options);
		});
		rows.push(
			row(vec![
				reset,
				nothing().fill(),
				accent_button(text::ok(), |w: &mut Self| w.answer(true)).at_least(88.0, 0.0),
				button(text::cancel(), |w: &mut Self| w.answer(false)).at_least(88.0, 0.0).margin(8.0, 0.0, 0.0, 0.0),
			])
			.margin(0.0, 20.0, 0.0, 0.0),
		);
		framed(rows)
	}

	fn title(&self) -> String {
		if self.local { icons::zone_title() } else { icons::global_title() }.to_owned()
	}

	fn heard(&mut self, what: Box<dyn Any + Send>) {
		follow(what.as_ref());
	}

	fn probed(&mut self, answer: String) {
		say(&Said::Probed(answer));
	}

	fn key(&mut self, stroke: Stroke) -> bool {
		let accepted = stroke.is(VK_RETURN);
		let known = accepted || stroke.is(VK_ESCAPE);
		if known {
			self.answer(accepted);
		}
		known
	}
}
