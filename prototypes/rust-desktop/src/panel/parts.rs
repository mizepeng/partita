//! 设置窗口和各个对话框共用的几种排法，尺寸和 WPF 版一致。

use crate::ui::theme::Tone;
use crate::ui::window;
use crate::ui::*;

/// 页面最上面的大标题。
pub fn page_title<T>(name: &str) -> Node<T> {
	text(name).size(26.0).bold().margin(0.0, 4.0, 0.0, 6.0)
}

pub fn section<T>(name: &str) -> Node<T> {
	text(name).size(14.0).bold().margin(0.0, 20.0, 0.0, 8.0)
}

pub fn hint<T>(words: impl Into<String>) -> Node<T> {
	text(words).faint(0.7).margin(0.0, 2.0, 0.0, 0.0)
}

/// 橙色的提醒。
pub fn caution<T>(words: impl Into<String>) -> Node<T> {
	text(words).tone(Tone::Caution).margin(0.0, 2.0, 0.0, 0.0)
}

/// 一行名称，下面跟着说明。
pub fn words<T>(label: &str, about: &str) -> Node<T> {
	column(vec![text(label), hint(about).when(!about.is_empty())])
}

pub fn card<T>(content: Node<T>) -> Node<T> {
	column(vec![content]).back(Back::Card).corner(window::card_corner()).padding(16.0, 12.0, 16.0, 12.0).margin(0.0, 0.0, 0.0, 4.0)
}

/// 不能用的时候整张变淡，变多淡由排版来定。
pub fn usable<T>(card: Node<T>, on: bool) -> Node<T> {
	card.enabled(on)
}

/// 左边是说明，右边是控件。
pub fn beside<T>(left: Node<T>, right: Node<T>) -> Node<T> {
	row(vec![left.fill().margin(0.0, 0.0, 12.0, 0.0).at(Align::Center), right.at(Align::Center)])
}

/// 只有一个勾选框的卡片。
pub fn tick<T: 'static>(label: &str, about: &str, on: bool, act: impl Fn(&mut T) + 'static) -> Node<T> {
	card(check(on, words(label, about), act).named(label))
}

/// 滑块和右边的数，`wide` 是数占多宽。
pub fn measured<T>(slider: Node<T>, shown: impl Into<String>, wide: f32) -> Node<T> {
	row(vec![slider.fill().at(Align::Center), text(shown).unwrapped().aligned(Align::End).fixed(wide).at(Align::Center)])
}

/// 名称、滑块和数排成一行。
pub fn gauge<T>(name: &str, left: f32, slider: Node<T>, shown: impl Into<String>) -> Node<T> {
	row(vec![text(name).fixed(left).at(Align::Center), measured(slider.named(name), shown, 52.0).fill()])
}

/// 一块颜色，点了换一种。
pub fn swatch<T>(color: Option<[f32; 4]>, size: f32, room: f32, name: &str, act: impl Fn(&mut T) + 'static) -> Node<T> {
	let tone = Tone::Fixed(color.unwrap_or([0.0; 4]));
	let block = stack(vec![nothing()]).fixed(size).tall(size).back(Back::Fill(tone, true)).corner(4.0);
	press(stack(vec![block.at(Align::Center)]), act).back(Back::Button).padding(room, room, room, room).tip(name).named(name)
}

/// 颜色写成 `#1E1E1E`。
pub fn hex(color: [f32; 4]) -> String {
	let [r, g, b] = [0, 1, 2].map(|i| (color[i] * 255.0).round() as u8);
	format!("#{r:02X}{g:02X}{b:02X}")
}

/// 单独一行写这个，画成一条分隔线。
const RULE: &str = "---";

/// 对话框的正文。空行是段落间距，「• 」开头的是列表项，折行后和第一行对齐；
/// 「# 」和「## 」开头的是两级小标题，单独一行 `---` 是分隔线。
pub fn passage<T>(message: &str) -> Node<T> {
	const HEIGHT: f32 = 21.0;
	let (mut rows, mut gap) = (Vec::new(), false);
	for line in message.lines() {
		if line.trim().is_empty() {
			gap = !rows.is_empty();
			continue;
		}
		let space = if std::mem::take(&mut gap) { 12.0 } else { 0.0 };
		rows.push(if line == RULE {
			crate::ui::line().margin(0.0, 8.0, 0.0, 8.0)
		} else if let Some(title) = line.strip_prefix("# ") {
			text(title).size(16.0).bold().line_height(HEIGHT).margin(0.0, space, 0.0, 4.0)
		} else if let Some(title) = line.strip_prefix("## ") {
			text(title).bold().line_height(HEIGHT).margin(0.0, space, 0.0, 4.0)
		} else if let Some(item) = line.strip_prefix("• ") {
			row(vec![text("•").line_height(HEIGHT).margin(0.0, 0.0, 8.0, 0.0).at(Align::Start), text(item).line_height(HEIGHT).fill()]).margin(0.0, space, 0.0, 0.0)
		} else {
			text(line).line_height(HEIGHT).margin(0.0, space, 0.0, 0.0)
		});
	}
	column(rows)
}

/// 盖在整个窗口上的对话框，点了第几个按钮由 `act` 处理。
pub fn covering<T: 'static>(title: &str, message: &str, buttons: &[String], act: impl Fn(&mut T, usize) + Clone + 'static) -> Node<T> {
	let body = column(vec![text(title).size(18.0).bold().margin(0.0, 0.0, 0.0, 12.0), passage(message), answers(buttons, act)]);
	cover(stack(vec![body.padding(24.0, 20.0, 24.0, 20.0).back(Back::Popup).corner(8.0).fixed(460.0).at(Align::Center)]).back(Back::Smoke))
}

/// 对话框下面靠右的一排按钮，第一个是主要的。
pub fn answers<T: 'static>(buttons: &[String], act: impl Fn(&mut T, usize) + Clone + 'static) -> Node<T> {
	let buttons = buttons.iter().enumerate().map(|(i, name)| {
		let act = act.clone();
		let made = if i == 0 { accent_button(name, move |w: &mut T| act(w, i)) } else { button(name, move |w: &mut T| act(w, i)) };
		made.at_least(96.0, 0.0).margin(8.0, 0.0, 0.0, 0.0)
	});
	row(buttons.collect()).at(Align::End).margin(0.0, 24.0, 0.0, 0.0)
}
