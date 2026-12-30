//! 设置窗口这一组窗口的外衣：自己画的标题栏、底色、阅读底色和边框，下拉列表也跟着它。
//!
//! 样子和 WPF 版 `Themes/SettingsFrame.xaml`、`Views/SettingsAppearance.cs` 一致，各项怎么算在 `panel/coat.rs`。

use std::rc::Rc;

use windows::Win32::Graphics::Direct2D::ID2D1Bitmap1;
use windows::core::Result;

use super::backdrop::Fill;
use super::theme::Color;
use super::*;
use crate::text;
use crate::text::settings as t;

/// 标题栏多高。
pub const BAR: f32 = 34.0;
/// 标题栏的按钮多宽。
const BUTTON: f32 = 44.0;
/// 关闭按钮停着鼠标时的红色，和 Windows 11 的标题栏一样，深浅主题相同。
pub const RED: Color = [196.0 / 255.0, 43.0 / 255.0, 28.0 / 255.0, 1.0];
/// 下拉列表的亚克力把后面的界面模糊多少。
const HAZE: f32 = 12.0;

#[derive(Clone, Debug, PartialEq)]
pub struct Coat {
	pub light: bool,
	pub contrast: bool,
	pub fill: Fill,
	/// 窗口的圆角，最大化时不用。
	pub corner: f32,
	/// 底色和阅读底色，后一种盖在前一种上面。
	pub tint: Color,
	pub paper: Color,
	/// 阅读底色到窗口的四边变淡，露出玻璃。
	pub fading: bool,
	/// 空的是不画边框。
	pub rim: Option<Color>,
	/// 标题栏的文字。
	pub ink: Color,
	/// 卡片的底，空的是跟主题一样。
	pub card: Option<Color>,
	/// 下拉列表的圆角和阅读底色。
	pub list: (f32, Color),
}

/// 上下两头淡、中间浓的一层，`part` 是两头和中间各留几成。
fn banded([r, g, b, a]: Color) -> [(f32, Color); 4] {
	let faint = |part: f32| [r, g, b, (a * part * 255.0).round().max(1.0) / 255.0];
	[(0.0, faint(0.22)), (0.025, faint(0.9)), (0.975, faint(0.9)), (1.0, faint(0.22))]
}

/// 关闭按钮的底，鼠标停上去才有，按着时淡一点。
pub const fn leaving(fill: Color) -> Back {
	Back::Shade([[0.0; 4], fill, [fill[0], fill[1], fill[2], 0.8]])
}

impl Coat {
	/// 导航里各项和卡片的圆角。
	pub fn card_corner(&self) -> f32 {
		(self.corner * 0.75).min(8.0)
	}

	/// 套在界面上面的标题栏。`sizable` 是能改大小，`full` 是最大化着。
	pub fn bar<T: 'static>(&self, title: &str, icon: Option<Rc<Picture>>, sizable: bool, full: bool, chosen: [Color; 2]) -> Node<T> {
		let ink = Tone::Fixed(self.ink);
		let action = |symbol: char, name: &str, act: fn()| {
			let face = stack(vec![glyph(symbol, 11.0).tone(ink).at(Align::Center)]).fixed(BUTTON).tall(BAR);
			press(face, move |_| act()).back(Back::Subtle).corner(0.0).aside().tip(name).named(name)
		};
		let (fill, over) = if self.contrast { (chosen[0], chosen[1]) } else { (RED, [1.0; 4]) };
		let close = stack(vec![glyph('\u{E8BB}', 11.0).tone(Tone::Flip(self.ink, over)).at(Align::Center)]).fixed(BUTTON).tall(BAR);
		let icon = icon.map_or_else(nothing, |icon| picture(icon, 16.0, 16.0).at(Align::Center).margin(14.0, 0.0, 8.0, 0.0));
		row(vec![
			icon,
			text(title).unwrapped().trimmed().tone(ink).fill().at(Align::Center),
			action('\u{E921}', t::minimize_window(), window::minimize).when(sizable),
			if full { action('\u{E923}', t::restore_window(), window::restore) } else { action('\u{E922}', t::maximize_window(), window::maximize) }.when(sizable),
			press(close, |_| window::ask_to_close()).back(leaving(fill)).corner(0.0).aside().tip(text::close()).named(text::close()),
		])
		.tall(BAR)
	}

	/// 画控件以前铺底。
	pub fn lay(&self, c: &Canvas, all: Area) -> Result<()> {
		c.fill(all, 0.0, self.tint);
		if self.fading {
			return c.vignette(all, &banded(self.paper), &[(0.0, 50.0 / 255.0), (0.022, 1.0), (0.978, 1.0), (1.0, 50.0 / 255.0)]);
		}
		c.fill(all, 0.0, self.paper);
		Ok(())
	}

	/// 画完控件以后描边。
	pub fn edge(&self, c: &Canvas, all: Area, corner: f32) {
		if let Some(rim) = self.rim {
			c.outline(all, corner, rim, c.hair());
		}
	}

	/// 下拉列表的底。`glass` 是折射过的窗口画面。
	pub fn sheet(&self, c: &Canvas, area: Area, glass: Option<&ID2D1Bitmap1>) -> Result<()> {
		let (corner, paper) = self.list;
		let solid = self.tint[3] >= 1.0;
		let under = if solid || glass.is_some() { None } else { Some(c.behind(area)?) };
		c.shadow(area, corner);
		match (glass, self.fill) {
			_ if solid => {}
			(Some(glass), _) => c.rounded(area, corner, || {
				c.bitmap(glass, area);
				Ok(())
			})?,
			// 窗口垫的就是模糊的壁纸，挖开就露出来。
			(None, Fill::Paper(_)) => c.punch(area, corner),
			(None, Fill::Bare) => c.restore(&under.expect("上面取过"), area, corner, 0.0)?,
			(None, _) => c.restore(&under.expect("上面取过"), area, corner, HAZE)?,
		}
		c.fill(area, corner, self.tint);
		if self.fading {
			c.falling(area, corner, &banded(paper))?;
		} else {
			c.fill(area, corner, paper);
		}
		if let Some(rim) = self.rim {
			c.outline(area, corner, rim, c.hair());
		}
		Ok(())
	}
}
