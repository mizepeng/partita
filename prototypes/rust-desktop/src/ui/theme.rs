//! 控件的颜色：和 WPF 的 Fluent 主题一致，跟随系统的深浅色和强调色。高对比度时改用系统颜色。

use windows::Win32::Graphics::Gdi::{COLOR_BTNFACE, COLOR_GRAYTEXT, COLOR_HIGHLIGHT, COLOR_HIGHLIGHTTEXT, COLOR_HOTLIGHT, COLOR_WINDOW, COLOR_WINDOWTEXT, GetSysColor, SYS_COLOR_INDEX};
use windows::Win32::System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_BINARY, RegGetValueW};
use windows::core::w;

use crate::ambience::Ambience;
use crate::registry;

/// 红、绿、蓝和不透明度，0 到 1，没有预乘。
pub type Color = [f32; 4];

/// 文字和图形用哪种颜色，具体是什么由主题定。
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Tone {
	#[default]
	Primary,
	Secondary,
	Accent,
	OnAccent,
	Link,
	Caution,
	Critical,
	Success,
	/// 写死的颜色。
	Fixed(Color),
	/// 平时的颜色，和鼠标停在所在的按钮上时的。
	Flip(Color, Color),
	/// 自己配的颜色，高对比度主题下换成系统的文字颜色，后一项为真就换成链接的颜色。
	Own(Color, bool),
}

/// 系统的强调色和它深浅不同的几种，从浅到深，正中间是本来的颜色。
type Shades = [[u8; 3]; 7];

const BLUE: Shades = [[0x99, 0xEB, 0xFF], [0x4C, 0xC2, 0xFF], [0x00, 0x91, 0xF8], [0x00, 0x78, 0xD4], [0x00, 0x67, 0xC0], [0x00, 0x3E, 0x92], [0x00, 0x1A, 0x68]];

#[derive(Clone, Debug, PartialEq)]
pub struct Palette {
	pub dark: bool,
	pub contrast: bool,
	pub font: String,
	/// 没有云母背景时的底色。
	pub base: Color,
	pub text: Color,
	pub faint: Color,
	pub disabled: Color,
	pub link: Color,
	pub accent: Color,
	pub on_accent: Color,
	pub accent_disabled: Color,
	pub on_accent_disabled: Color,
	/// 导航里选中的一项。
	pub selected: Color,
	pub caution: Color,
	pub critical: Color,
	pub success: Color,
	pub card: Color,
	pub card_edge: Color,
	pub divider: Color,
	/// 控件的底色，依次是平时、鼠标停在上面、按着、不能用。
	pub control: [Color; 4],
	/// 正在输入的文本框。
	pub writing: Color,
	/// 控件边框上缘和下缘的颜色。
	pub edge: [Color; 2],
	/// 勾选框、文本框下缘和滑块轨道这些醒目的线。
	pub strong: Color,
	pub strong_disabled: Color,
	/// 没有勾选的勾选框里面，依次是平时、鼠标停在上面、按着。
	pub well: [Color; 3],
	pub solid: Color,
	/// 平时透明的控件，鼠标停在上面和按着时。
	pub subtle: [Color; 2],
	/// 搜索结果的一行，鼠标停在上面和选中时。
	pub row: [Color; 2],
	/// 下拉列表和提示。
	pub popup: Color,
	pub popup_edge: Color,
	/// 焦点框的外圈和内圈。
	pub focus: [Color; 2],
	/// 盖住后面内容的一层。
	pub smoke: Color,
}

pub const fn argb(value: u32) -> Color {
	let [b, g, r, a] = value.to_le_bytes();
	[r as f32 / 255.0, g as f32 / 255.0, b as f32 / 255.0, a as f32 / 255.0]
}

fn opaque([r, g, b]: [u8; 3], alpha: f32) -> Color {
	[f32::from(r) / 255.0, f32::from(g) / 255.0, f32::from(b) / 255.0, alpha]
}

/// 读系统的强调色。
fn accents() -> Shades {
	let mut data = [0u8; 32];
	let mut size = data.len() as u32;
	let path = w!(r"Software\Microsoft\Windows\CurrentVersion\Explorer\Accent");
	let read = unsafe { RegGetValueW(HKEY_CURRENT_USER, path, w!("AccentPalette"), RRF_RT_REG_BINARY, None, Some(data.as_mut_ptr().cast()), Some(&mut size)) };
	if read.is_err() || size < 28 {
		return BLUE;
	}
	std::array::from_fn(|i| [data[i * 4], data[i * 4 + 1], data[i * 4 + 2]])
}

/// 应用用不用深色。
pub fn is_dark() -> bool {
	registry::number(HKEY_CURRENT_USER, w!(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize"), w!("AppsUseLightTheme")) == Some(0)
}

impl Palette {
	/// 跟随系统现在的样子。
	pub fn read() -> Self {
		Self::read_as(is_dark())
	}

	/// 深浅由窗口自己定，别的跟随系统。
	pub fn read_as(dark: bool) -> Self {
		let around = Ambience::read();
		let mut palette = if around.contrast { Self::contrast() } else { Self::plain(dark, accents()) };
		palette.font = around.font;
		palette
	}

	pub fn plain(dark: bool, accents: Shades) -> Self {
		let [_, light, _, middle, deep, deeper, _] = accents;
		if dark {
			return Self {
				dark,
				contrast: false,
				font: String::new(),
				base: argb(0xFF20_2020),
				text: argb(0xFFFF_FFFF),
				faint: argb(0xC5FF_FFFF),
				disabled: argb(0x5DFF_FFFF),
				link: opaque(accents[0], 1.0),
				accent: opaque(light, 1.0),
				on_accent: argb(0xFF00_0000),
				accent_disabled: argb(0x28FF_FFFF),
				on_accent_disabled: argb(0x87FF_FFFF),
				selected: opaque(middle, 0.6),
				caution: argb(0xFFFC_E100),
				critical: argb(0xFFFF_99A4),
				success: argb(0xFF6C_CB5F),
				card: argb(0x0DFF_FFFF),
				card_edge: argb(0x1900_0000),
				divider: argb(0x15FF_FFFF),
				control: [0x0FFF_FFFF, 0x15FF_FFFF, 0x08FF_FFFF, 0x0BFF_FFFF].map(argb),
				writing: argb(0xB31E_1E1E),
				edge: [0x18FF_FFFF, 0x12FF_FFFF].map(argb),
				strong: argb(0x8BFF_FFFF),
				strong_disabled: argb(0x28FF_FFFF),
				well: [0x1900_0000, 0x0BFF_FFFF, 0x12FF_FFFF].map(argb),
				solid: argb(0xFF45_4545),
				subtle: [0x0FFF_FFFF, 0x0AFF_FFFF].map(argb),
				row: [0x12FF_FFFF, 0x24FF_FFFF].map(argb),
				popup: argb(0xFF2C_2C2C),
				popup_edge: argb(0x3300_0000),
				focus: [0xFFFF_FFFF, 0xB300_0000].map(argb),
				smoke: argb(0x4D00_0000),
			};
		}
		Self {
			dark,
			contrast: false,
			font: String::new(),
			base: argb(0xFFF3_F3F3),
			text: argb(0xE400_0000),
			faint: argb(0x9E00_0000),
			disabled: argb(0x5C00_0000),
			link: opaque(deeper, 1.0),
			accent: opaque(deep, 1.0),
			on_accent: argb(0xFFFF_FFFF),
			accent_disabled: argb(0x3700_0000),
			on_accent_disabled: argb(0xFFFF_FFFF),
			selected: opaque(middle, 0.4),
			caution: argb(0xFF9D_5D00),
			critical: argb(0xFFC4_2B1C),
			success: argb(0xFF0F_7B0F),
			card: argb(0xB3FF_FFFF),
			card_edge: argb(0x0F00_0000),
			divider: argb(0x0F00_0000),
			control: [0xB3FF_FFFF, 0x80F9_F9F9, 0x4DF9_F9F9, 0x4DF9_F9F9].map(argb),
			writing: argb(0xFFFF_FFFF),
			edge: [0x0F00_0000, 0x2900_0000].map(argb),
			strong: argb(0x7200_0000),
			strong_disabled: argb(0x3700_0000),
			well: [0x0600_0000, 0x0F00_0000, 0x1800_0000].map(argb),
			solid: argb(0xFFFF_FFFF),
			subtle: [0x0900_0000, 0x0600_0000].map(argb),
			row: [0x0A00_0000, 0x1400_0000].map(argb),
			popup: argb(0xFFF9_F9F9),
			popup_edge: argb(0x0F00_0000),
			focus: [0xE400_0000, 0xB3FF_FFFF].map(argb),
			smoke: argb(0x4D00_0000),
		}
	}

	/// 高对比度只用系统给的几种颜色，全都不透明。
	fn contrast() -> Self {
		let color = |index: SYS_COLOR_INDEX| {
			let [r, g, b, _] = unsafe { GetSysColor(index) }.to_le_bytes();
			opaque([r, g, b], 1.0)
		};
		let (window, text, gray, chosen, on_chosen, face) = (color(COLOR_WINDOW), color(COLOR_WINDOWTEXT), color(COLOR_GRAYTEXT), color(COLOR_HIGHLIGHT), color(COLOR_HIGHLIGHTTEXT), color(COLOR_BTNFACE));
		let bright = |c: Color| c[0] * 0.299 + c[1] * 0.587 + c[2] * 0.114;
		Self {
			dark: bright(window) < 0.5,
			contrast: true,
			font: String::new(),
			base: window,
			text,
			faint: text,
			disabled: gray,
			link: color(COLOR_HOTLIGHT),
			accent: chosen,
			on_accent: on_chosen,
			accent_disabled: gray,
			on_accent_disabled: window,
			selected: chosen,
			caution: text,
			critical: text,
			success: text,
			card: window,
			card_edge: text,
			divider: text,
			control: [face, face, face, window],
			writing: window,
			edge: [text; 2],
			strong: text,
			strong_disabled: gray,
			well: [window; 3],
			solid: face,
			subtle: [face; 2],
			row: [face; 2],
			popup: window,
			popup_edge: text,
			focus: [text, window],
			smoke: [window[0], window[1], window[2], 0.6],
		}
	}

	pub fn tone(&self, tone: Tone) -> Color {
		match tone {
			Tone::Primary => self.text,
			Tone::Secondary => self.faint,
			Tone::Accent => self.accent,
			Tone::OnAccent => self.on_accent,
			Tone::Link => self.link,
			Tone::Caution => self.caution,
			Tone::Critical => self.critical,
			Tone::Success => self.success,
			Tone::Fixed(color) | Tone::Flip(color, _) => color,
			Tone::Own(_, link) if self.contrast => if link { self.link } else { self.text },
			Tone::Own(color, _) => color,
		}
	}
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn colors_are_split_into_parts() {
		assert_eq!(argb(0x80FF_0033), [1.0, 0.0, 0.2, 128.0 / 255.0]);
	}

	#[test]
	fn dark_uses_the_lighter_accent() {
		let mut shades = BLUE;
		shades[1] = [255, 0, 0];
		shades[4] = [0, 0, 255];
		assert_eq!(Palette::plain(true, shades).accent, [1.0, 0.0, 0.0, 1.0]);
		assert_eq!(Palette::plain(false, shades).accent, [0.0, 0.0, 1.0, 1.0]);
	}
}
