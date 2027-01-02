//! 图标视图里图标的大小和间距。规则与 WPF 版 `IconLayout.cs` 一致。

use serde::{Deserialize, Serialize};

use super::{AppSettings, FenceSettings, IconSizeMode, kept};

/// 大小是 DIP，间距是原来留白的百分比。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct IconLayout {
	pub size: i32,
	pub wide: i32,
	pub tall: i32,
}

/// 一个分区自己设的几项，空的跟随全局。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct IconOptions {
	pub size: Option<i32>,
	pub wide: Option<i32>,
	pub tall: Option<i32>,
}

/// 正在预览、还没定下来的。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IconTrial {
	/// 只改这个分区，空的是全局的。
	pub id: Option<String>,
	pub options: IconOptions,
}

impl IconLayout {
	pub const SIZES: (i32, i32) = (24, 96);
	pub const WIDEST: i32 = 200;
	pub const TALLEST: i32 = 300;
	pub const DEFAULT: Self = Self { size: 48, wide: 100, tall: 100 };

	pub const fn options(self) -> IconOptions {
		IconOptions { size: Some(self.size), wide: Some(self.wide), tall: Some(self.tall) }
	}

	/// 内容有多宽，DIP。`font` 是名称的字号。
	///
	/// 间距调小时，名称仍然放得下三个字，字号很大时也不比原来的宽。
	pub fn content_width(self, names: bool, font: f64) -> f64 {
		let (size, extra) = (f64::from(self.size), if names { 44.0 } else { 16.0 });
		if self.wide >= 100 {
			return size + extra * f64::from(self.wide) / 100.0;
		}
		let least = if names { (font * 3.0).ceil().clamp(size, size + extra) } else { size };
		least + (size + extra - least) * f64::from(self.wide) / 100.0
	}

	/// 图标上面、名称下面、图标和名称之间各留多高，DIP。
	pub fn gaps(self, names: bool) -> [f64; 3] {
		let tall = f64::from(self.tall) / 100.0;
		[5.0 * tall, 4.0 * tall, if names { 4.0 } else { 4.0 * tall }]
	}
}

impl IconOptions {
	/// 没有单独设的用 `standard` 里的。
	pub fn resolve(self, standard: IconLayout) -> IconLayout {
		IconLayout {
			size: self.size.unwrap_or(standard.size).clamp(IconLayout::SIZES.0, IconLayout::SIZES.1),
			wide: self.wide.unwrap_or(standard.wide).clamp(0, IconLayout::WIDEST),
			tall: self.tall.unwrap_or(standard.tall).clamp(0, IconLayout::TALLEST),
		}
	}
}

impl IconSizeMode {
	/// 菜单和设置里的次序。
	pub const ALL: [Self; 4] = [Self::Small, Self::Medium, Self::Large, Self::ExtraLarge];

	/// 正好是哪一档。
	pub fn exactly(size: i32) -> Option<Self> {
		Self::ALL.into_iter().find(|m| m.dip() == size)
	}

	/// 最接近的一档，旧版只认得这个。一样近的取小的。
	fn nearest(size: i32) -> Self {
		Self::ALL.into_iter().min_by_key(|m| (m.dip() - size).abs()).unwrap_or_default()
	}
}

/// 存成最接近的一档，不正好是这一档时另存一份精确的。
fn split(size: i32) -> (IconSizeMode, Option<i32>) {
	let mode = IconSizeMode::nearest(size);
	(mode, (mode.dip() != size).then_some(size))
}

impl AppSettings {
	pub fn icon_layout(&self) -> IconLayout {
		let size = self.default_icon_size_dip.unwrap_or_else(|| self.default_icon_size.dip());
		IconOptions { size: Some(size), wide: Some(self.default_icon_horizontal_spacing), tall: Some(self.default_icon_vertical_spacing) }.resolve(IconLayout::DEFAULT)
	}

	/// 一个分区画成什么样，正在预览就按预览的。取图标用的大小不看预览，另算。
	pub fn icons_shown(&self, fence: &FenceSettings) -> IconLayout {
		let (own, standard) = (fence.icon_options(), self.icon_layout());
		match &self.icon_trial {
			Some(trial) if trial.id.is_none() => own.resolve(trial.options.resolve(standard)),
			Some(trial) if trial.id.as_ref() == Some(&fence.id) => trial.options.resolve(standard),
			_ => own.resolve(standard),
		}
	}

	pub fn set_icon_layout(&mut self, layout: IconLayout) {
		kept::chose(&mut self.extra, kept::DEFAULT_ICON_SIZE);
		(self.default_icon_size, self.default_icon_size_dip) = split(layout.size);
		(self.default_icon_horizontal_spacing, self.default_icon_vertical_spacing) = (layout.wide, layout.tall);
	}
}

impl FenceSettings {
	pub fn icon_options(&self) -> IconOptions {
		IconOptions { size: self.icon_size_dip.or_else(|| self.icon_size.map(IconSizeMode::dip)), wide: self.icon_horizontal_spacing, tall: self.icon_vertical_spacing }
	}

	pub fn set_icon_options(&mut self, options: IconOptions) {
		kept::chose(&mut self.extra, kept::ICON_SIZE);
		let size = options.size.map(split);
		(self.icon_size, self.icon_size_dip) = (size.map(|s| s.0), size.and_then(|s| s.1));
		(self.icon_horizontal_spacing, self.icon_vertical_spacing) = (options.wide, options.tall);
	}
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn an_exact_size_is_kept_beside_the_nearest_preset() {
		let mut all = AppSettings::default();
		assert_eq!(all.icon_layout(), IconLayout::DEFAULT);
		all.set_icon_layout(IconLayout { size: 60, wide: 0, tall: 250 });
		assert_eq!((all.default_icon_size, all.default_icon_size_dip), (IconSizeMode::Large, Some(60)));
		assert_eq!(all.icon_layout(), IconLayout { size: 60, wide: 0, tall: 250 });
		all.set_icon_layout(IconLayout { size: 32, wide: 100, tall: 100 });
		assert_eq!((all.default_icon_size, all.default_icon_size_dip), (IconSizeMode::Small, None));
		assert_eq!([40, 56, 80].map(|s| split(s).0), [IconSizeMode::Small, IconSizeMode::Medium, IconSizeMode::Large]);
	}

	#[test]
	fn a_zone_overrides_item_by_item() {
		let (mut all, mut own) = (AppSettings::default(), FenceSettings::default());
		all.set_icon_layout(IconLayout { size: 64, wide: 150, tall: 50 });
		own.set_icon_options(IconOptions { tall: Some(999), ..Default::default() });
		assert_eq!(own.icon_options().resolve(all.icon_layout()), IconLayout { size: 64, wide: 150, tall: 300 });
		// 旧版只写了一档。
		let old = FenceSettings { icon_size: Some(IconSizeMode::ExtraLarge), ..Default::default() };
		assert_eq!(old.icon_options().size, Some(96));
	}

	#[test]
	fn a_trial_shows_without_being_kept() {
		let (all, own) = (AppSettings::default(), FenceSettings { id: "a".into(), icon_vertical_spacing: Some(50), ..Default::default() });
		let options = IconOptions { size: Some(70), wide: Some(20), tall: Some(200) };
		let shown = |id: Option<&str>| AppSettings { icon_trial: Some(IconTrial { id: id.map(Into::into), options }), ..all.clone() }.icons_shown(&own);
		assert_eq!(shown(None), IconLayout { size: 70, wide: 20, tall: 50 });
		assert_eq!(shown(Some("a")), IconLayout { size: 70, wide: 20, tall: 200 });
		assert_eq!(shown(Some("b")), IconLayout { tall: 50, ..IconLayout::DEFAULT });
		let kept = serde_json::to_string(&AppSettings { icon_trial: Some(IconTrial { id: None, options }), ..all.clone() }).unwrap();
		assert_eq!(kept, serde_json::to_string(&all).unwrap());
	}

	#[test]
	fn names_keep_room_when_spacing_shrinks() {
		let at = |wide| IconLayout { wide, ..IconLayout::DEFAULT };
		assert_eq!([0, 50, 100, 200].map(|w| at(w).content_width(true, 12.0)), [48.0, 70.0, 92.0, 136.0]);
		assert_eq!([0, 100].map(|w| at(w).content_width(true, 30.0)), [90.0, 92.0]);
		assert_eq!([0, 100, 200].map(|w| at(w).content_width(false, 12.0)), [48.0, 64.0, 80.0]);
	}
}
